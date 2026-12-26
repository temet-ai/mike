import json
import os
import pathlib
import subprocess
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

SCRIPT = pathlib.Path(__file__).with_name("blind-check")
SESSION = "00000000-0000-0000-0000-000000000001"
DRAWN = {"number": 12, "key": "k", "point": "directive", "path": "/decisions/check/k"}
FACTS = "the words of a private session"


class Mike(BaseHTTPRequestHandler):
    answer = (200, DRAWN)
    seen = []

    def do_POST(self):
        Mike.seen.append((self.path, json.loads(self.rfile.read(int(self.headers["content-length"])))))
        self.reply(*Mike.answer)

    def do_GET(self):
        Mike.seen.append((self.path, None))
        self.reply(*Mike.answer)

    def reply(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


class BlindCheck(unittest.TestCase):
    def run_script(self, answer, *arguments, session=SESSION):
        server = HTTPServer(("127.0.0.1", 0), Mike)
        Mike.answer, Mike.seen = answer, []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        environment = {**os.environ, "MIKE_INSPECT_URL": f"http://127.0.0.1:{server.server_port}",
                       "MIKE_WEB_URL": "http://localhost:9990", "CLAUDE_CODE_SESSION_ID": session}
        done = subprocess.run([str(SCRIPT), *arguments], env=environment, capture_output=True, text=True, timeout=20)
        server.shutdown()
        server.server_close()
        return done

    def test_draw_binds_the_check_to_its_own_session_and_prints_number_and_address(self):
        done = self.run_script((200, {**DRAWN, "facts": FACTS}), "draw", "directive")
        self.assertEqual(done.stdout, "blind check 12\nhttp://localhost:9990/decisions/check/k\n")
        self.assertEqual(Mike.seen, [("/api/decisions/blind-checks", {"point": "directive", "session_id": SESSION})])

    def test_draw_without_a_session_asks_mike_nothing(self):
        done = self.run_script((200, DRAWN), "draw", "directive", session="")
        self.assertEqual(done.returncode, 1)
        self.assertEqual(Mike.seen, [])

    def test_a_refusal_is_printed_as_mike_words_it(self):
        done = self.run_script((503, {"error": "mike runs on its local fallback database"}), "draw", "directive")
        self.assertEqual(done.returncode, 1)
        self.assertIn("fallback database", done.stderr)
        self.assertEqual(len(Mike.seen), 1)

    def test_a_refusal_in_other_words_shows_its_code_only(self):
        done = self.run_script((500, [FACTS]), "status")
        self.assertIn("HTTP 500", done.stderr)
        self.assertNotIn(FACTS, done.stderr)

    def test_status_prints_counts_and_nothing_else_it_was_sent(self):
        point = {"point": "directive", "label": FACTS, "drawn": 3, "answered": 2, "unsure": 1, "mike_agreed": 2}
        done = self.run_script((200, {"points": [point]}), "status")
        self.assertEqual(done.stdout, "directive drawn 3 answered 2 unsure 1\n")

    def test_no_command_passes_an_answer(self):
        done = self.run_script((200, DRAWN), "answer", "12")
        self.assertEqual(done.returncode, 2)
        self.assertEqual(Mike.seen, [])


if __name__ == "__main__":
    unittest.main()
