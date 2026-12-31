import contextlib, io, json, os, pathlib, random, subprocess, sys, tempfile, threading, time, unittest

import_error = None
try:
    import mlx.core as mx, numpy as np
    import reader_exam, reader_model, reader_train
except ImportError as e: import_error = str(e)

CONFIG = {"hidden_size": 32, "num_attention_heads": 2, "num_hidden_layers": 3, "intermediate_size": 48, "local_attention": 16, "global_attn_every_n_layers": 2, "global_rope_theta": 160000.0, "local_rope_theta": 10000.0, "vocab_size": 50290}
ABOUT = {"questions": ["p/green", "p/which", "any"], "answers": {"p/green": ["no", "yes"], "p/which": [], "any": []}, "dynamic": ["p/which", "any"], "worded": [], "same": {}, "tokens": 512}
GREEN, MARK = 40, 50286


def case(n, r, split="train", shares=None):
    """Green when the word is there; of the marked answers the one that is followed by the word."""
    green, at = r.random() < 0.5, r.randrange(3); words = [r.randrange(50, 90) for _ in range(12)]; words[r.randrange(12)] = GREEN if green else 45; told = "yes" if green else "no"; both = dict(split=split, n=n, at=n if split == "test" else None, kind="learned", source="outcome", group=f"session:{n}")
    marked = [x for k in range(3) for x in (MARK, GREEN if k == at else 45, r.randrange(50, 90))]
    return [dict(both, q="p/green", name="p/green", shared=[], own=[50281, *words, 50282], marks=[], keys=None, said=None if shares else told, shares={told: 0.9, "yes" if told == "no" else "no": 0.1} if shares else None),
            dict(both, n=n + 100_000, q="p/which", name="p/which", shared=[50281, *words], own=[*marked, 50282], marks=[0, 3, 6], keys=["a", "b", "c"], said="abc"[at], shares=None)]


@unittest.skipIf(import_error, import_error)
class Train(unittest.TestCase):
    def setUp(self):
        mx.set_default_device(mx.cpu); whole = reader_train.in_half; reader_train.in_half = lambda weights: weights; self.addCleanup(setattr, reader_train, "in_half", whole); mx.random.seed(3);  # MLX 0.33 crashes when it learns in half precision on the processor
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); self.at = pathlib.Path(folder.name); reader_train.HOME = self.at
        (self.at / "config.json").write_text(json.dumps(CONFIG)); whole = reader_model.Reader(CONFIG, 1, 2); mx.save_safetensors(str(self.at / "encoder.safetensors"), {k: v for k, v in reader_train.tree_flatten(whole.parameters()) if k.split(".")[0] in reader_model.ENCODER})

    def test_it_reads_as_the_encoder_written_out_that_the_exam_uses(self):
        reader = reader_model.start(self.at, 2, 3); reader.asks, reader.lean = [mx.random.normal(x.shape) for x in (reader.asks, reader.lean)]; reader.eval(); r = np.random.default_rng(4); shared, own = r.integers(0, 90, 30), r.integers(0, 90, 45); marks = [2, 9, 30]
        w = {k: np.array(v, np.float64) for k, v in reader_train.tree_flatten(reader.parameters())}; want = reader_exam.encoder(w, CONFIG, [shared, own])
        asks = [dict(q=q, shared=30, marks=[30 + m for m in marks], aim=[1.0], counts=1) for q in (0, 1)]; ids, block, text, question, start, at, *_ = reader_train.batch([((*map(int, shared), *map(int, own)), 30, asks)], 3); read = reader.read(ids, block); self.assertLess(np.abs(np.array(read[0, :75]) - want).max(), 1e-3)
        fixed, there = reader.answer(read[text], block[text], start, question, at)
        for q in (0, 1):
            for scores, answers in ((fixed[q], 3), (there[q], 0)): got = np.array(mx.softmax(scores)); right = reader_exam.shares(w, want[:30], want[30:], marks, q, answers); self.assertLess(np.abs(got[:3] - right).max(), 1e-3)

    def test_it_learns_fixed_and_marked_answers_from_cases_and_from_shares(self):
        r = random.Random(1); rows = [row for n in range(400) for row in case(n, r)] + [row for n in range(500, 560) for row in case(n, r, "taught", True)[:1]] + [row for n in range(600, 660) for row in case(n, r, "test")]
        (self.at / "data.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows)); (self.at / "about.json").write_text(json.dumps(ABOUT)); said = io.StringIO()
        reader_train.QUESTIONS_LEARN, reader_train.ENCODER_LEARNS, reader_train.WARM, reader_train.TOKENS_A_STEP = 3e-3, 3e-3, 10, 2048
        with contextlib.redirect_stdout(said): reader_train.main(self.at, self.at, self.at / "reader-1", 8)
        told = json.loads(said.getvalue().splitlines()[-1])["after_test"]; self.assertEqual((told["cases"], (learned := json.loads((self.at / "examples.json").read_text()))["taught"]), (120, 60)); self.assertEqual((learned["labels"], learned["questions"]), (0, 2)); self.assertGreater(learned["outcomes"], 700); self.assertGreaterEqual(told["right"], 110, said.getvalue())
        questions = json.loads((self.at / "questions.json").read_text()); self.assertEqual([(q["set"], q["question"], q["cases"]) for q in questions], [("test", "p/green", 60), ("test", "p/which", 60)]); self.assertEqual(sum(q["after"] for q in questions), told["right"])
        about = json.loads((self.at / "reader-1.json").read_text()); self.assertEqual((about["name"], about["config"], about["tokens"]), ("reader-1", CONFIG, 512)); self.assertEqual(mx.load(str(self.at / "reader-1.safetensors"))["asks"].shape, (3, 2, 32))

    def test_it_waits_while_a_deploy_compiles_and_not_for_one_that_has_ended(self):
        build = subprocess.Popen([sys.executable, "-c", "input()"], stdin=subprocess.PIPE); (self.at / "pause").write_text(str(build.pid)); waiting = threading.Thread(target=reader_train.wait_for_builds); waiting.start(); end = time.time() + 5
        while not (self.at / "held").exists() and time.time() < end: time.sleep(0.01)
        self.assertTrue(waiting.is_alive()); build.communicate(b"\n"); waiting.join(5); self.assertFalse(waiting.is_alive() or (self.at / "held").exists())


if __name__ == "__main__": unittest.main()
