import json, pathlib, subprocess, sys, tempfile, unittest

HERE = pathlib.Path(__file__).parent


class Scores(unittest.TestCase):
    def scored(self, before, after):
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder)
            for who, right in (("before", before), ("after", after)):
                for which in ("test", "labelled"):
                    (root / f"{who}-{which}.txt").write_text(
                        f"{'turn_judge/reaction':52} {right:3} of  20   always the same   9\nALL {right} of 20, always the same 9, 31 s\n")
            subprocess.run([sys.executable, HERE / "scores.py", folder], capture_output=True, check=True)
            return json.loads((root / "scores.json").read_text()), json.loads((root / "questions.json").read_text())

    def test_what_mike_records(self):
        scores, questions = self.scored(10, 12)
        self.assertEqual(scores["after_test"], {"right": 12, "cases": 20, "always_the_same": 9})
        self.assertIn({"set": "test", "question": "turn_judge/reaction", "cases": 20, "always_the_same": 9, "before": 10, "after": 12}, questions)


if __name__ == "__main__":
    unittest.main()
