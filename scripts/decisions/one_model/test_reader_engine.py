import json, math, pathlib, sys, tempfile, unittest

import_error = None
try:
    import coremltools as ct, numpy as np
    from safetensors.numpy import save_file
    sys.path.insert(0, str(pathlib.Path(__file__).parent)); import reader_engine as engine
except ImportError as e: import_error = str(e)

CONFIG = {"hidden_size": 256, "num_attention_heads": 4, "num_hidden_layers": 3, "intermediate_size": 384, "local_attention": 128,
          "global_attn_every_n_layers": 2, "global_rope_theta": 160000.0, "local_rope_theta": 10000.0}
WORDS = 300


def made_up():
    r = np.random.default_rng(5); w = lambda *s: (r.standard_normal(s) / math.sqrt(s[-1])).astype(np.float32); near_one = lambda: (1 + 0.1 * r.standard_normal(256)).astype(np.float32)
    all_ = {"emb.weight": r.standard_normal((WORDS, 256)).astype(np.float32), "emb_norm.weight": near_one(), "norm.weight": near_one()}
    for n in range(3):
        all_ |= {f"layers.{n}.{k}.weight": v for k, v in {"Wqkv": w(768, 256) * 2, "Wo": w(256, 256), "Wi": w(768, 256), "Wm": w(256, 384), "mlp_norm": near_one()}.items()}
        if n: all_[f"layers.{n}.attn_norm.weight"] = near_one()
    return all_


def plain(w, texts):
    """The encoder written out: texts[0] is the shared one. Slow, and with nothing done for the engine."""
    ids = np.concatenate(texts); own = np.concatenate([[k] * len(t) for k, t in enumerate(texts)]); place = np.concatenate([np.arange(len(t)) + (len(texts[0]) if k else 0) for k, t in enumerate(texts)]); at = np.arange(len(ids))
    norm = lambda x, gain: (x - x.mean(1, keepdims=True)) / np.sqrt(x.var(1, keepdims=True) + 1e-5) * gain
    gelu = np.vectorize(lambda x: 0.5 * x * (1 + math.erf(x / math.sqrt(2))))
    same = own[:, None] == own[None]; sees = {True: same | (own[None] == 0), False: same & (abs(at[:, None] - at[None]) <= 64)}
    def turned(t, places, base):
        a = places[:, None] / base ** (np.arange(0, 64, 2) / 64); a = np.concatenate([a, a], 1); return t * np.cos(a) + np.concatenate([-t[:, 32:], t[:, :32]], 1) * np.sin(a)
    x = norm(w["emb.weight"][ids], w["emb_norm.weight"])
    for n in range(3):
        g = lambda k: w[f"layers.{n}.{k}.weight"]; whole = n % 2 == 0; h = norm(x, g("attn_norm")) if n else x; q, k, v = np.split(h @ g("Wqkv").T, 3, 1); out = []
        for i in range(0, 256, 64):
            spin = (place, 160000.0) if whole else (at, 10000.0); s = turned(q[:, i:i + 64], *spin) @ turned(k[:, i:i + 64], *spin).T / 8
            s = np.where(sees[whole], s, -np.inf); s = np.exp(s - s.max(1, keepdims=True)); out.append(s / s.sum(1, keepdims=True) @ v[:, i:i + 64])
        x = x + np.concatenate(out, 1) @ g("Wo").T; a, b = np.split(norm(x, g("mlp_norm")) @ g("Wi").T, 2, 1); x = x + (gelu(a) * b) @ g("Wm").T
    return norm(x, w["norm.weight"])


def page(w, texts, length):
    """The rows the server writes."""
    rows = np.zeros((1, length, 1, 416), np.float16); rows[..., 392:408] = -1; table = engine.word_table(w); at = 0
    for k, text in enumerate(texts):
        for t, word in enumerate(text):
            a = (t + (len(texts[0]) if k else 0)) / 160000.0 ** (np.arange(0, 64, 2) / 64); c = range(8)
            rows[0, at, 0] = np.concatenate([table[word], np.cos(a), np.cos(a), np.sin(a), np.sin(a), [100 * (i == k) for i in c], [-(k > 0 and i != k) for i in c], [-(i != k) for i in c], [0] * 8]); at += 1
    return rows


@unittest.skipIf(import_error, import_error)
class Engine(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "darwin", "Core ML runs on a Mac")
    def test_a_program_reads_as_the_plain_encoder_does(self):
        w = made_up(); r = np.random.default_rng(6); text = lambda n: r.integers(0, WORDS, n)
        for length, sizes in ((64, (0, 40)), (128, (20, 50, 45)), (320, (90, 100, 70, 40)), (576, (200, 330))):
            model = engine.program(w, CONFIG, length)
            spec = ct.models.MLModel(model.get_spec(), weights_dir=model.weights_dir, compute_units=ct.ComputeUnit.CPU_AND_NE)  # the processor alone rounds more: 0.9989
            texts = [text(n) for n in sizes]
            got = spec.predict({"page": page(w, texts, length)})["read"][0, :, 0].T[:sum(sizes)]; want = plain(w, texts)
            alike = (got * want).sum(1) / np.linalg.norm(got, axis=1) / np.linalg.norm(want, axis=1); self.assertGreater(alike.min(), 0.9998, length)

    def test_a_folder_has_what_the_server_loads(self):
        with tempfile.TemporaryDirectory() as folder:
            at = pathlib.Path(folder); w = made_up() | {"asks": np.zeros((2, 2, 256), np.float32), "pool.weight": np.zeros((256, 1536), np.float32)}; save_file(w, at / "one.safetensors")
            (at / "one.json").write_text(json.dumps({"config": CONFIG, "questions": ["a/b", "a/c"], "answers": {"a/b": ["yes", "no"]}, "dynamic": ["a/c"], "worded": [], "tokens": 512, "loss": 1})); (at / "out").mkdir(); written = []
            engine.write_program, engine.concurrent.futures.ProcessPoolExecutor, before = written.append, lambda n: Here(), (engine.write_program, engine.concurrent.futures.ProcessPoolExecutor)
            try: engine.main(str(at / "one.safetensors"), str(at / "one.json"), str(at / "out"))
            finally: engine.write_program, engine.concurrent.futures.ProcessPoolExecutor = before
            self.assertEqual([job[3] for job in written], list(range(64, 1025, 64))); told = json.loads((at / "out/reader.json").read_text())
            self.assertEqual((told["name"], told["turn"], told["lengths"][-1], told["start"], told["dynamic"]), ("one", 160000.0, 1024, 50281, ["a/c"])); self.assertNotIn("loss", told)
            self.assertEqual(json.loads((at / "out/answers.json").read_text()), {"asks": [2, 2, 256], "pool.weight": [256, 1536]}); self.assertEqual((at / "out/words.f16").stat().st_size, WORDS * 256 * 2)


class Here:
    def __enter__(self): return self
    def __exit__(self, *_): pass
    map = staticmethod(map)


if __name__ == "__main__": unittest.main()
