import json, os, pathlib, subprocess, sys, tempfile, unittest

HERE = pathlib.Path(__file__).parent
MODEL = '''
import pathlib
class Any:
    def __getitem__(self, at): return self
    def astype(self, kind): return self
def load(at, adapter_path=None):
    class Words:
        def apply_chat_template(self, talk, add_generation_prompt): return [0]
        def encode(self, word, add_special_tokens): return [0]
    class Model:
        args = type("Args", (), dict(tie_word_embeddings=False))
        def model(self, ids):
            with open(pathlib.Path.home()/"calls", "a") as out: out.write("x")
            return Any()
        def lm_head(self, last): return last
    return Model(), Words()
'''


class Score(unittest.TestCase):
    """The stand-in model always says the first word, yes."""
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); self.home = pathlib.Path(folder.name)
        self.root = self.home/".local/share/mike/one-model"; (self.root/"data").mkdir(parents=True); (self.home/"lib/mlx").mkdir(parents=True)
        (self.home/"lib/mlx/__init__.py").touch(); (self.home/"lib/mlx_lm.py").write_text(MODEL)
        (self.home/"lib/mlx/core.py").write_text("float32 = 0\ndef set_cache_limit(most): pass\ndef argmax(x): return 0\ndef array(x):\n    import mlx_lm; return mlx_lm.Any()\n")
        case = lambda axis, answer: json.dumps(dict(point="thread_status", axis=axis, messages=[{}, dict(content="Answer yes or no."), dict(content=answer)]))
        (self.root/"data/test.jsonl").write_text("\n".join([case("finished", "yes"), case("finished", "no"), case("parked", "no"), case("parked", "no"), case("parked", "no")]) + "\n")

    def score(self, *more):
        ran = subprocess.run([sys.executable, HERE/"score.py", "start", *more], capture_output=True, text=True, env=dict(os.environ, HOME=str(self.home), PYTHONPATH=str(self.home/"lib")))
        self.assertIn(ran.returncode, (0, 75), ran.stderr); return ran.returncode, [" ".join(l.split()) for l in ran.stdout.splitlines()]

    def calls(self): return len((self.home/"calls").read_text()) if (self.home/"calls").exists() else 0

    def test_each_question_is_counted_beside_its_commonest_answer(self):
        code, said = self.score()
        self.assertEqual((code, said[:2]), (0, ["thread_status/finished 1 of 2 always the same 1", "thread_status/parked 0 of 3 always the same 3"]))
        self.assertTrue(said[2].startswith("ALL 1 of 5, always the same 4,")); self.assertEqual((self.calls(), list(self.root.glob("*.done"))), (5, []))

    def test_it_goes_on_where_it_stopped(self):
        (self.root/"after-test.done").write_text("thread_status/finished                                 2 of   2   always the same   1\n")
        self.assertEqual(self.score()[1][0], "thread_status/finished 1 of 2 always the same 1"); before = self.calls()
        code, said = self.score("best")
        self.assertEqual((code, said[0], self.calls() - before), (0, "thread_status/finished 2 of 2 always the same 1", 3)); self.assertTrue(said[2].startswith("ALL 2 of 5"))

    def test_every_answer_has_its_turn_whatever_the_newest_were(self):
        of = lambda answer, many: [json.dumps(dict(point="thread_status", axis="finished", messages=[{}, dict(content="Answer yes or no."), dict(content=answer)]))] * many
        (self.root/"data/test.jsonl").write_text("\n".join(of("yes", 2) + of("no", 20)) + "\n")
        self.assertEqual(self.score("", "6")[1][0], "thread_status/finished 2 of 6 always the same 4")

    def test_a_deploy_stops_it_and_loses_nothing(self):
        (self.root/"pause").touch(); (self.root/"before-test.done").write_text("kept\n")
        self.assertEqual((self.score(), self.calls(), (self.root/"before-test.done").read_text()), ((75, []), 0, "kept\n"))


if __name__ == "__main__":
    unittest.main()
