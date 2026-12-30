import os, pathlib, shutil, subprocess, sys, tempfile, time, unittest

HERE = pathlib.Path(__file__).parent
SAVES = '''
import pathlib, sys, time
root = pathlib.Path.home()/".local/share/mike/one-model"; calls = root/"calls"
with open(calls, "a") as out: out.write(pathlib.Path(__file__).stem + "\\n")
if calls.read_text().count(pathlib.Path(__file__).stem) == 1:
    while not (root/"pause").exists(): time.sleep(0.05)
    sys.exit(75)
print("ALL 1 of 1")
'''


@unittest.skipUnless(shutil.which("zsh"), "run.sh is a zsh script")
class Run(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup)
        self.user = pathlib.Path(folder.name) / "home"; self.data = self.user / ".local/share/mike/one-model"; self.code = self.data / "code"
        (self.data / "venv/bin").mkdir(parents=True); self.code.mkdir(); (self.data / "venv/bin/python").symlink_to(sys.executable)
        shutil.copy(HERE / "run.sh", self.code); (self.code / "guard.sh").write_text("")
        for name in ("train.py", "score.py"): (self.code / name).write_text(SAVES)

    def start(self, part):
        run = subprocess.Popen(["zsh", self.code / "run.sh", part], env=dict(os.environ, HOME=str(self.user)))
        self.addCleanup(lambda: (run.kill(), run.wait())); return run

    def until(self, there):
        for _ in range(200):
            if there(): return
            time.sleep(0.05)
        self.fail("it did not happen in 10 s")

    def waits_and_goes_on(self, part, calls):
        run = self.start(part); self.until((self.data / "calls").exists); (self.data / "pause").write_text(str(os.getpid()))
        self.until((self.data / "held").exists); self.assertIsNone(run.poll())
        (self.data / "pause").unlink(); self.assertEqual(run.wait(20), 0); self.assertFalse((self.data / "held").exists())
        self.assertEqual((self.data / "calls").read_text().split(), calls)

    def test_training_waits_for_a_build_and_goes_on(self): self.waits_and_goes_on("train", ["train", "train"])

    def test_scoring_waits_for_a_build_and_goes_on(self):
        (self.data / "trained").touch(); self.waits_and_goes_on("score", ["score"] * 5)

    def test_a_deploy_that_was_killed_holds_nothing(self):
        ended = subprocess.Popen(["true"]); ended.wait(); (self.data / "calls").write_text("train\n")
        (self.data / "pause").write_text(str(ended.pid)); self.assertEqual(self.start("train").wait(20), 0)
        self.assertFalse((self.data / "pause").exists())


if __name__ == "__main__":
    unittest.main()
