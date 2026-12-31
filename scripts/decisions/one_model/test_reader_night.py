import http.server, json, os, pathlib, plistlib, shutil, subprocess, sys, tempfile, threading, time, unittest

HERE = pathlib.Path(__file__).parent


@unittest.skipUnless(shutil.which("zsh"), "reader_night.sh is a zsh script")
class Night(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); top = pathlib.Path(folder.name); self.user, self.code, self.tools = top / "home", top / "code", top / "bin"; self.data = self.user / ".local/share/mike/one-model"; self.reader = self.data / "reader"
        for made in (self.data / "venv/bin", self.reader / "encoder", self.user / "Library/LaunchAgents", self.code, self.tools): made.mkdir(parents=True)
        (self.data / "venv/bin/python").symlink_to(sys.executable); (self.reader / "encoder/encoder.safetensors").write_text("x"); shutil.copy(HERE / "reader_night.sh", self.code)
        self.script("caffeinate", 'shift; exec "$@"'); self.script("mike", 'echo "mike $*" >> "$HOME/calls"'); (self.code / "reader_cases.py").write_text('print("40 cases")'); (self.code / "reader_teach.py").write_text('print("30 calls")')
        self.trains('open(sys.argv[3] + ".json", "w").write("{}"); print("trained well")'); self.packs(); test = self

        class Server(http.server.BaseHTTPRequestHandler):
            def do_GET(self): self.send_response(200); self.end_headers(); self.wfile.write(json.dumps(dict(name=test.serves())).encode())
            def log_message(self, *_): pass
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server); threading.Thread(target=server.serve_forever, daemon=True).start(); self.addCleanup(server.server_close); self.addCleanup(server.shutdown)
        self.plist = self.user / "Library/LaunchAgents/ai.temet.mike.decision-reader.plist"; self.plist.write_bytes(plistlib.dumps(dict(ProgramArguments=["reader-server", "readers", "127.0.0.1", str(server.server_port)])))

    def serves(self): packed = self.user / "packed"; return packed.read_text().strip() if packed.exists() else "reader-before"
    def script(self, name, body): path = self.tools / name; path.write_text(f"#!/bin/sh\n{body}\n"); path.chmod(0o755)
    def trains(self, body): (self.code / "reader_train.py").write_text(f'import os, sys; open(os.path.expanduser("~/calls"), "a").write("train\\n"); {body}\n')
    def packs(self, body='basename "$1" .safetensors > "$HOME/packed"'): (self.code / "reader_pack.sh").write_text(body + "\n")

    def night(self):
        env = dict(os.environ, HOME=str(self.user), MIKE_BIN=str(self.tools / "mike"), PATH=f"{self.tools}:{os.environ['PATH']}", WITHIN="1"); ended = subprocess.run(["zsh", self.code / "reader_night.sh"], env=env, capture_output=True, text=True, timeout=30)
        calls = self.user / "calls"; return ended.returncode, calls.read_text() if calls.exists() else "", ended.stdout + ended.stderr

    def left(self): return {name for name in ("going", "trained", "calls.jsonl", "data.jsonl") if (self.reader / name).exists()}

    def test_a_trained_reader_is_recorded_as_live_once_the_server_has_taken_it(self):
        code, calls, said = self.night(); self.assertEqual((code, self.left()), (0, set()), said); self.assertRegex(calls, r"decisions calls --days 14 --each 500 --and \S+/taught.jsonl --out"); self.assertRegex(calls, r"--name reader-\d{12} --went live"); self.assertIn("trained well", said)

    def test_a_reader_the_server_does_not_take_is_recorded_as_failed(self):
        self.packs("true"); code, calls, said = self.night(); self.assertEqual((code, "went live" in calls), (1, False), said); self.assertIn("the server does not take it", calls); self.assertNotIn("going", self.left())

    def test_it_learns_again_after_four_hours(self):
        self.night(); self.assertEqual(self.night()[1].count("train\n"), 1); old = time.time() - 5 * 3600; os.utime(self.reader / "done", (old, old)); self.assertEqual(self.night()[1].count("train\n"), 2)

    def test_a_training_that_failed_is_not_tried_again_at_once(self):
        self.trains('sys.exit("out of memory")'); self.assertEqual(self.night()[0], 1); code, calls, said = self.night(); self.assertEqual((code, calls.count("train\n")), (0, 1), said)

    def test_a_reader_that_could_not_be_recorded_is_recorded_later_without_learning_again(self):
        self.script("mike", 'case "$*" in *model-run*) exit 1;; esac'); self.assertEqual(self.night()[0], 1); self.assertLessEqual({"going", "trained"}, self.left())
        self.script("mike", 'echo "mike $*" >> "$HOME/calls"'); code, calls, said = self.night(); self.assertEqual((code, calls.count("train\n"), calls.count("--went live")), (0, 1, 1), said)

    def test_what_went_wrong_is_recorded_without_the_figures_of_the_training_before(self):
        [(self.reader / name).write_text("[]") for name in ("examples.json", "scores.json", "questions.json")]; self.trains('sys.exit("out of memory")'); code, calls, said = self.night(); self.assertEqual(code, 1, said); self.assertRegex(calls, r"--failed reader-\d{12}: its training failed: out of memory"); self.assertFalse((self.user / "packed").exists())
        folder = pathlib.Path(calls.split("model-run --folder ")[1].split()[0]); self.assertEqual({f.name for f in folder.iterdir()}, {"going"}); self.assertTrue((self.reader / "questions.json").exists())

    def test_a_night_without_new_lessons_still_trains(self):
        (self.code / "reader_teach.py").write_text('import sys; sys.exit("nobody answers")'); code, calls, said = self.night(); self.assertEqual((code, "--went live" in calls), (0, True), said); self.assertIn("taught nothing: nobody answers", said)

    def test_a_machine_without_the_server_does_nothing(self): self.plist.unlink(); (self.reader / "going").write_text("2026-12-31T00:00:00Z"); self.assertEqual((self.night(), self.left()), ((0, "", ""), set()))


if __name__ == "__main__": unittest.main()
