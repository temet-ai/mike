import http.server, json, pathlib, plistlib, random, tempfile, threading, unittest

import reader_teach
from test_reader_cases import call


class Teach(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); self.home = pathlib.Path(folder.name); (self.home / "reader").mkdir(); self.heard, self.breaks, test = [], False, self

        class Larger(http.server.BaseHTTPRequestHandler):
            def do_POST(self):
                heard = json.loads(self.rfile.read(int(self.headers["content-length"]))); test.heard.append((self.path, heard)); self.send_response(500 if test.breaks else 200); self.end_headers()
                self.wfile.write(json.dumps(dict(answers={key: dict(type="noul", noul=0.7) for key in heard["questions"]})).encode())
            def log_message(self, *_): pass
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Larger); threading.Thread(target=server.serve_forever, daemon=True).start(); self.addCleanup(server.server_close); self.addCleanup(server.shutdown)
        self.service = self.home / "larger.plist"; self.service.write_bytes(plistlib.dumps(dict(ProgramArguments=["llama-server", "--host", "127.0.0.1", "--port", str(server.server_port), "-ngl", "99"])))

    def teach(self, calls, most=600, wrong=()):
        (self.home / "reader/calls.jsonl").write_text("".join(json.dumps(line) + "\n" for line in calls)); (self.home / "reader/questions.json").write_text(json.dumps([dict(question=name, cases=10, after=10 - n) for name, n in wrong]))
        reader_teach.main(self.home, self.service, most); return [json.loads(line) for line in (self.home / "reader/taught.jsonl").read_text().splitlines()]

    def test_what_was_asked_and_said_is_kept_and_a_call_is_asked_once(self):
        calls = [call(1, 5, by=None, facts={"note": "a", "_learning": {"x": 1}})]; line, = self.teach(calls); self.assertEqual((line["record"], line["answers"]["thread_status/finished"]["yes"], line["asked"]["thread_status/finished"]["type"]), (1, 0.7, "noul"))
        self.assertEqual(self.heard, [("/v1/systemone", dict(state='{"note": "a"}', questions=calls[0]["questions"]))]); self.assertEqual(len(self.teach(calls)), 1); self.assertEqual(len(self.heard), 1)

    def test_old_wordings_and_what_the_larger_model_answered_live_are_not_asked(self):
        self.assertEqual(sorted(line["record"] for line in self.teach([call(1, 5, by=None, version="thread_status_v1"), call(2, 5), call(3, 5, by=None), call(4, 5, by="local/reader-20261231")])), [3, 4])

    def test_what_the_reader_gets_wrong_and_what_is_asked_often_comes_first(self):
        calls = [call(at, at, by=None) for at in range(100)] + [call(200 + at, at, by=None, axis="parked", version="thread_status_other_v1") for at in range(100)]; wrong = reader_teach.how_wrong(self.home); self.assertEqual(wrong("thread_status/new"), 0.5)
        got = reader_teach.chosen(calls, set(), lambda name: 0.5 if name.endswith("parked") else 0.05, 50, random.Random(2)); self.assertGreater(sum("parked" in line["questions"] for line in got), 33); self.assertEqual(len({line["id"] for line in got}), 50)
        seldom = [dict(line, point="fleet_triage", asked_at=line["asked_at"] - 86400 * (1 + at)) for at, line in enumerate(calls[:100])]; got = reader_teach.chosen(calls[:100] + seldom, set(), lambda name: 0.5, 50, random.Random(2)); self.assertGreater(sum(line["point"] == "thread_status" for line in got), 38)

    def test_a_part_is_drawn_at_random_even_of_questions_the_reader_always_got_right(self):
        calls = [call(at, at, by=None) for at in range(100)]; self.assertEqual(len(reader_teach.chosen(calls, set(), lambda name: 0, 50, random.Random(2))), 10)

    def test_it_ends_when_the_larger_model_does_not_answer(self):
        self.breaks = True; reader_teach.time.sleep, slept = (lambda _: None), reader_teach.time.sleep; self.addCleanup(setattr, reader_teach.time, "sleep", slept); self.assertEqual(self.teach([call(at, at, by=None) for at in range(20)]), []); self.assertEqual(len(self.heard), reader_teach.FAILURES_IN_A_ROW)


if __name__ == "__main__": unittest.main()
