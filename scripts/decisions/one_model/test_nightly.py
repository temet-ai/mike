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
        self.stub("run.sh", 'echo trained >> "$HOME/calls"; touch trained'); self.stub("pack.sh", 'mkdir fused; touch "$HOME/.local/share/mike/models/$1.gguf"')
        self.stub("serve.sh", 'echo "serve $1" >> "$HOME/calls"'); self.stub("better.py", "raise SystemExit(0)")

    def script(self, path, body): path.write_text("#!/bin/sh\n" + body + "\n"); path.chmod(0o755)

    def stub(self, name, body): (self.code / name).write_text(body + "\n")

    def night(self):
        env = dict(os.environ, HOME=str(self.user), MIKE_BIN=str(self.tools / "mike"), PATH=f"{self.tools}:{os.environ['PATH']}")
        ended = subprocess.run(["zsh", self.code / "nightly.sh"], env=env, capture_output=True, text=True)
        calls = self.user / "calls"; return ended.returncode, calls.read_text() if calls.exists() else "", ended.stdout + ended.stderr

    def test_better_model_goes_live_and_is_what_the_next_night_starts_from(self):
        code, calls, said = self.night()
        self.assertEqual(code, 0, said); self.assertIn("serve mike-decisions-", calls); self.assertIn("--went live", calls)
        self.assertTrue((self.data / "previous").is_dir() and (self.data / "start").is_dir())
        self.assertFalse((self.data / "start-4bit").exists() or (self.data / "going").exists() or (self.data / "fused").exists())
        self.assertEqual((self.data / "split.json").read_text(), "next")

    def test_model_that_is_not_right_more_often_is_not_served(self):
        self.stub("better.py", "raise SystemExit(1)"); code, calls, said = self.night()
        self.assertEqual(code, 0, said); self.assertNotIn("serve", calls); self.assertIn("--went kept", calls); self.assertTrue((self.data / "start-4bit").exists())

    def test_few_new_examples_train_nothing(self):
        self.stub("prepare.py", 'print(\'{"new": 3}\')'); code, calls, said = self.night()
        self.assertEqual((code, "trained" in calls, (self.data / "going").exists()), (0, False, False), said)

    def test_interrupted_training_goes_on_without_new_examples(self):
        self.stub("run.sh", 'echo stopped >> "$HOME/calls"; exit 1'); code, calls, _ = self.night()
        self.assertEqual(code, 1); self.assertIn("--failed", calls); self.assertTrue((self.data / "going").exists())
        self.stub("run.sh", 'echo trained >> "$HOME/calls"; touch trained'); code, calls, said = self.night()
        self.assertEqual((code, calls.count("training-set")), (0, 1), said); self.assertIn("--went live", calls)

    def test_model_that_cannot_answer_leaves_the_old_start(self):
        self.stub("serve.sh", "exit 1"); code, calls, said = self.night()
        self.assertEqual(code, 1, said); self.assertIn("--went failed", calls); self.assertTrue((self.data / "start-4bit").exists()); self.assertFalse((self.data / "previous").exists())

    def test_machine_without_the_model_does_nothing(self):
        (self.user / "Library/LaunchAgents/ai.temet.mike.local-judge.plist").unlink()
        self.assertEqual(self.night()[:2], (0, ""))


if __name__ == "__main__":
    unittest.main()
