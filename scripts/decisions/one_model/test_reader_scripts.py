import os, pathlib, plistlib, shutil, subprocess, tempfile, unittest

HERE = pathlib.Path(__file__).parent


@unittest.skipUnless(shutil.which("zsh"), "these are zsh scripts")
class Scripts(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); self.at = pathlib.Path(folder.name); self.home = self.at / "home"; self.readers = self.home / ".local/share/mike/readers"
        (self.at / "bin").mkdir(); self.home.mkdir(); self.job = self.home / "Library/LaunchAgents/ai.temet.mike.decision-reader.plist"; self.program = self.home / ".local/share/mike/bin/reader-server"

    def stub(self, name, does): f = self.at / "bin" / name; f.write_text(f"#!/bin/sh\n{does}\n"); f.chmod(0o755); return f

    def run_it(self, script, *given, **more):
        env = dict(os.environ, HOME=str(self.home), PATH=f"{self.at / 'bin'}:{os.environ['PATH']}", **more)
        return subprocess.run(["zsh", HERE / script, *map(str, given)], env=env, capture_output=True, text=True, timeout=30)

    def pack(self, name, does='echo "{}" > "$4/reader.json"'):
        for f in (f"{name}.safetensors", f"{name}.json", "tokenizer.json"): (self.at / f).write_text("x")
        return self.run_it("reader_pack.sh", self.at / f"{name}.safetensors", self.at / "tokenizer.json", PYTHON=str(self.stub("python", does)))

    def there(self): return sorted(f.name for f in self.readers.iterdir())

    def test_a_reader_is_moved_into_place_when_it_is_complete(self):
        done = self.pack("one"); self.assertEqual(done.returncode, 0, done.stderr); self.assertEqual(self.there(), ["one"]); self.assertEqual(sorted(f.name for f in (self.readers / "one").iterdir()), ["reader.json", "tokenizer.json"])

    def test_a_failed_build_leaves_the_reader_that_is_there(self):
        self.pack("one"); (self.readers / "one/mark").touch(); self.assertNotEqual(self.pack("one", 'touch "$4/half"; exit 3').returncode, 0); self.assertEqual(self.there(), ["one"]); self.assertTrue((self.readers / "one/mark").exists())

    def test_only_the_three_newest_stay(self):
        for age, name in enumerate(("e", "d", "c", "b")): self.pack(name); os.utime(self.readers / name, (1e9 + age, 1e9 + age))
        self.pack("a"); self.assertEqual(self.there(), ["a", "b", "c"])

    def test_missing_weights_are_named(self):
        done = self.run_it("reader_pack.sh", self.at / "none.safetensors", self.at / "tokenizer.json"); self.assertEqual(done.returncode, 1); self.assertIn("none.safetensors", done.stdout)

    def install(self, answers, trial=True):
        self.stub("clang", 'while [ "$1" != -o ]; do shift; done; echo "$BUILD" > "$2"'); self.stub("launchctl", f'echo "$@" >> {self.at}/calls'); self.stub("curl", f'case "$*" in *//127.0.0.1:12447/*) exit {0 if trial else 7};; esac; exit {0 if answers else 7}'); self.stub("sleep", "exit 0")
        return self.run_it("reader_install.sh", "127.0.0.1", "11447", BUILD="new" if answers and trial else "bad", WITHIN="3")

    def test_the_job_runs_the_server(self):
        done = self.install(True); self.assertEqual(done.returncode, 0, done.stderr); job = plistlib.loads(self.job.read_bytes())
        self.assertEqual(job["ProgramArguments"], [str(self.program), str(self.readers), "127.0.0.1", "11447"]); self.assertEqual((job["KeepAlive"], job["ThrottleInterval"], job["ProcessType"]), (True, 1, "Interactive"))
        self.assertEqual([c.split()[0] for c in (self.at / "calls").read_text().splitlines()], ["bootout", "bootstrap"]); self.assertEqual([f.name for f in self.program.parent.iterdir()], ["reader-server"])

    def test_the_server_before_it_comes_back(self):
        self.install(True); self.assertEqual(self.install(False).returncode, 1); self.assertEqual(self.program.read_text().strip(), "new"); self.assertTrue(self.job.exists()); self.assertEqual((self.at / "calls").read_text().split()[-3], "bootstrap")

    def test_a_server_that_fails_its_trial_changes_nothing(self):
        self.install(True); before = (self.at / "calls").read_text(); self.assertEqual(self.install(True, trial=False).returncode, 1); self.assertEqual((self.at / "calls").read_text(), before); self.assertEqual([f.name for f in self.program.parent.iterdir()], ["reader-server"]); self.assertEqual(self.program.read_text().strip(), "new")

    def test_a_first_install_that_fails_leaves_no_job(self): self.assertEqual(self.install(False).returncode, 1); self.assertFalse(self.job.exists())


if __name__ == "__main__": unittest.main()
