import json, os, pathlib, shutil, subprocess, sys, tempfile, unittest

HERE = pathlib.Path(__file__).parent


@unittest.skipUnless(shutil.which("zsh"), "nightly.sh is a zsh script")
class Nightly(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory(); self.addCleanup(self.folder.cleanup)
        top = pathlib.Path(self.folder.name); self.user, self.code, self.tools = top / "home", top / "code", top / "bin"
        self.data = self.user / ".local/share/mike/one-model"; self.models = self.user / ".local/share/mike/models"
        for made in (self.data / "venv/bin", self.data / "start", self.data / "start-4bit", self.models, self.user / "Library/LaunchAgents", self.code, self.tools): made.mkdir(parents=True)
        (self.user / "Library/LaunchAgents/ai.temet.mike.local-judge.plist").touch()
        shutil.copy(HERE / "nightly.sh", self.code); (self.data / "venv/bin/python").symlink_to(sys.executable)
        self.script(self.tools / "caffeinate", 'shift; exec "$@"'); self.script(self.tools / "mike", 'echo "mike $*" >> "$HOME/calls"')
        self.stub("prepare.py", 'import pathlib; print(\'{"new": 100}\'); pathlib.Path("split.next.json").write_text("next")')
        self.stub("run.sh", 'echo "$1" >> "$HOME/calls"; [ "$1" = train ] && touch trained; true'); self.stub("pack.sh", 'mkdir fused; touch "$HOME/.local/share/mike/models/$1.gguf"')
        self.stub("serve.sh", 'echo "serve $1" >> "$HOME/calls"'); self.stub("scores.py", "")
        self.stub("reader_night.sh", 'echo reader >> "$HOME/calls"')

    def script(self, path, body): path.write_text("#!/bin/sh\n" + body + "\n"); path.chmod(0o755)

    def stub(self, name, body): (self.code / name).write_text(body + "\n")

    def night(self, hour="21", by="schedule"):
        env = dict(os.environ, ONE_MODEL_HOUR=hour, MIKE_JOB_TRIGGER=by, HOME=str(self.user), MIKE_BIN=str(self.tools / "mike"), PATH=f"{self.tools}:{os.environ['PATH']}")
        ended = subprocess.run(["zsh", self.code / "nightly.sh"], env=env, capture_output=True, text=True)
        calls = self.user / "calls"; return ended.returncode, calls.read_text() if calls.exists() else "", ended.stdout + ended.stderr

    def test_the_schedule_starts_no_training_by_day_and_a_person_can(self):
        for hour in ("04", "08", "19"): self.assertEqual(self.night(hour=hour)[:2], (0, ""))
        self.assertIn("--went live", self.night(hour="08", by="manual")[1])

    def test_a_night_that_was_cut_off_goes_on_by_day(self):
        for name, text in (("going", "2026-12-30T20:05:00Z"), ("trained", ""), ("served", "mike-decisions-1\n"), ("split.next.json", "next")): (self.data / name).write_text(text)
        self.assertIn("--went live", self.night(hour="09")[1]); self.assertFalse((self.data / "going").exists())

    def test_a_training_that_could_not_be_recorded_is_recorded_the_next_hour(self):
        self.script(self.tools / "mike", 'case "$*" in *model-run*) exit 1;; esac'); code, _, said = self.night()
        self.assertEqual((code, (self.data / "going").exists(), (self.data / "previous").exists()), (1, True, False), said)
        self.script(self.tools / "mike", 'echo "mike $*" >> "$HOME/calls"')
        code, calls, said = self.night(hour="09"); self.assertEqual((code, calls.count("--went live"), (self.data / "going").exists(), (self.data / "previous").is_dir()), (0, 1, False, True), said)

    def test_trained_model_goes_live_before_it_is_scored_and_the_next_night_starts_from_it(self):
        code, calls, said = self.night()
        self.assertEqual(code, 0, said); self.assertLess(calls.index("train\n"), calls.index("serve mike-decisions-")); self.assertLess(calls.index("serve mike-decisions-"), calls.index("score\n"))
        self.assertIn("--went live", calls); self.assertTrue((self.data / "previous").is_dir() and (self.data / "start").is_dir())
        self.assertEqual([left for left in ("start-4bit", "going", "fused", "served", "night.pid") if (self.data / left).exists()], [])
        self.assertEqual((self.data / "split.json").read_text(), "next")

    def test_the_reader_learns_after_the_larger_model_and_a_fault_of_it_ends_nothing(self):
        self.stub("reader_night.sh", 'echo reader >> "$HOME/calls"; exit 1'); code, calls, said = self.night()
        self.assertEqual((code, (self.data / "going").exists()), (0, False), said); self.assertLess(calls.index("--went live"), calls.index("reader\n"))

    def test_a_readers_night_that_was_cut_off_goes_on_by_day_and_alone(self):
        (self.data / "reader").mkdir(); (self.data / "reader/going").touch(); self.assertEqual(self.night(hour="09")[:2], (0, "reader\n"))

    def test_a_reader_that_cannot_be_recorded_does_not_keep_the_night_from_starting(self):
        (self.data / "reader").mkdir(); (self.data / "reader/going").touch(); code, calls, said = self.night(); self.assertEqual(code, 0, said); self.assertIn("--went live", calls)

    def test_the_reader_learns_when_there_is_nothing_new_for_the_larger_model_and_when_that_fails(self):
        self.stub("prepare.py", 'print(\'{"new": 3}\')'); self.assertIn("reader\n", self.night()[1])
        self.stub("prepare.py", 'print(\'{"new": 100}\')'); self.stub("run.sh", "exit 1"); code, calls, _ = self.night(); self.assertEqual((code, calls.count("reader\n")), (1, 2))

    def test_a_stop_while_scoring_does_not_put_the_model_live_twice(self):
        for name, text in (("going", "2026-12-30T20:05:00Z"), ("trained", ""), ("served", "mike-decisions-1\n"), ("split.next.json", "next")): (self.data / name).write_text(text)
        (self.data / "fused").mkdir(); code, calls, said = self.night()
        self.assertEqual(code, 0, said); self.assertNotIn("serve ", calls); self.assertIn("--name mike-decisions-1 --went live", calls)

    def test_scores_that_fail_leave_the_new_model_live(self):
        self.stub("run.sh", 'echo "$1" >> "$HOME/calls"; [ "$1" = train ]'); code, calls, said = self.night()
        self.assertEqual(code, 0, said); self.assertIn("--went live", calls)

    def test_a_second_start_leaves_a_running_night_alone(self):
        (self.data / "night.pid").write_text(str(os.getpid())); self.assertEqual(self.night()[:2], (0, ""))

    def test_few_new_examples_train_nothing(self):
        self.stub("prepare.py", 'print(\'{"new": 3}\')'); code, calls, said = self.night()
        self.assertEqual((code, "train\n" in calls, (self.data / "going").exists()), (0, False, False), said)

    def test_interrupted_training_goes_on_without_new_examples(self):
        self.stub("run.sh", 'echo stopped >> "$HOME/calls"; exit 1'); code, calls, _ = self.night()
        self.assertEqual(code, 1); self.assertIn("--failed", calls); self.assertTrue((self.data / "going").exists())
        self.stub("run.sh", 'echo "$1" >> "$HOME/calls"'); code, calls, said = self.night()
        self.assertEqual((code, calls.count("training-set")), (0, 1), said); self.assertIn("--went live", calls)

    def test_failed_training_is_recorded_with_the_error_when_there_is_one(self):
        self.stub("run.sh", 'echo "training failed" >> run.log; exit 1'); code, calls, said = self.night()
        self.assertEqual(code, 1, said); self.assertIn("--failed training failed\n", calls)
        self.stub("run.sh", 'echo "training failed" >> run.log; printf "a trace\\nout of memory\\n" >> run.err; exit 1'); code, calls, said = self.night()
        self.assertEqual(code, 1, said); self.assertIn("--failed training failed: out of memory\n", calls)

    def test_model_that_cannot_answer_leaves_the_old_start(self):
        self.stub("serve.sh", "exit 1"); code, calls, said = self.night()
        self.assertEqual(code, 1, said); self.assertIn("could not be put live", calls); self.assertTrue((self.data / "start-4bit").exists()); self.assertFalse((self.data / "previous").exists())

    def test_machine_without_the_model_does_nothing(self):
        (self.user / "Library/LaunchAgents/ai.temet.mike.local-judge.plist").unlink()
        self.assertEqual(self.night()[:2], (0, ""))


if __name__ == "__main__":
    unittest.main()
