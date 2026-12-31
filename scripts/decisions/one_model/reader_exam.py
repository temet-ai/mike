"""The exam a reader brings with it: made-up pages, and the shares the encoder gives when it is worked out by hand here.
The server takes it when it loads the reader and a case at a time while it runs. It compares the reader with itself: it says
whether the engine and the server work as they should, and nothing about how often the reader is right.
exam.u32 holds, for each case: how many numbers the request has, the request (reader_pages.h), how many the reply has, the reply."""
import math

import numpy as np

CASES, SIZES = 24, ((0, 12), (0, 60), (0, 128), (0, 250), (40, 60, 90), (110, 80, 120, 130), (30, 20), (0, 500))
START, END = 50281, 50282
gelu = np.vectorize(lambda x: 0.5 * x * (1 + math.erf(x / math.sqrt(2))), otypes=[np.float64])


def encoder(w, config, texts):
    """The encoder written out: texts[0] is the shared one. Slow, and with nothing done for the engine."""
    d, layers, every, reach = (config[k] for k in ("hidden_size", "num_hidden_layers", "global_attn_every_n_layers", "local_attention")); head = d // config["num_attention_heads"]
    ids = np.concatenate(texts).astype(int); own = np.concatenate([[k] * len(t) for k, t in enumerate(texts)]); place = np.concatenate([np.arange(len(t)) + (len(texts[0]) if k else 0) for k, t in enumerate(texts)]); at = np.arange(len(ids))
    norm = lambda x, gain: (x - x.mean(1, keepdims=True)) / np.sqrt(x.var(1, keepdims=True) + 1e-5) * gain
    same = own[:, None] == own[None]; sees = {True: same | (own[None] == 0), False: same & (abs(at[:, None] - at[None]) <= reach // 2)}
    def turned(t, places, base):
        a = places[:, None] / base ** (np.arange(0, head, 2) / head); a = np.concatenate([a, a], 1); half = head // 2; return t * np.cos(a) + np.concatenate([-t[:, half:], t[:, :half]], 1) * np.sin(a)
    x = norm(w["emb.weight"][ids], w["emb_norm.weight"])
    for n in range(layers):
        g = lambda k: w[f"layers.{n}.{k}.weight"]; whole = n % every == 0; h = norm(x, g("attn_norm")) if n else x; q, k, v = np.split(h @ g("Wqkv").T, 3, 1); out = []
        for i in range(0, d, head):
            spin = (place, config["global_rope_theta"]) if whole else (at, config["local_rope_theta"]); s = turned(q[:, i:i + head], *spin) @ turned(k[:, i:i + head], *spin).T / math.sqrt(head)
            s = np.where(sees[whole], s, -np.inf); s = np.exp(s - s.max(1, keepdims=True)); out.append(s / s.sum(1, keepdims=True) @ v[:, i:i + head])
        x = x + np.concatenate(out, 1) @ g("Wo").T; a, b = np.split(norm(x, g("mlp_norm")) @ g("Wi").T, 2, 1); x = x + (gelu(a) * b) @ g("Wm").T
    return norm(x, w["norm.weight"])


def shares(w, shared, own, marks, question, answers):
    """The shares of a question about one part. shared and own are its rows of the reading; answers: how many, 0 where they are marked."""
    soft = lambda z: np.exp(z - z.max()) / np.exp(z - z.max()).sum(); h = np.concatenate([shared, own]); asks = w["asks"][question].reshape(-1, h.shape[1])
    looks = [soft((h @ w["look.weight"].T) @ a / math.sqrt(h.shape[1])) @ h for a in asks]; seen = [own[0], own.mean(0), *looks] + ([abs(looks[0] - looks[1]), looks[0] * looks[1]] if len(looks) == 2 else [])
    if answers: return soft(w["answers"][question, :answers] @ gelu(w["pool.weight"] @ np.concatenate(seen) + w["pool.bias"]) + w["lean"][question, :answers])
    return soft(np.array([gelu(w["mark.weight"] @ np.concatenate([own[m], looks[0]]) + w["mark.bias"]) @ w["marked"][question] for m in marks]))


def write(w, about, folder):
    """Every question comes up at least once when there are not more of them than places."""
    r = np.random.default_rng(1067); names = about["questions"]; many = [0 if q in about["dynamic"] else len(about["answers"][q]) for q in names]; order = list(r.permutation(len(names))); out = []; most = min(50000, len(w["emb.weight"]) - 3); first, last = min(START, most + 1), min(END, most + 2)
    text = lambda n: np.concatenate([[first], r.integers(200, most, n - 2), [last]])
    for case in range(CASES):
        sizes = SIZES[case % len(SIZES)]; texts = [text(n) if n else np.zeros(0, int) for n in sizes]; h = encoder(w, about["config"], texts); ends = np.cumsum([len(t) for t in texts]); asked, reply = [1, len(texts[0]), len(texts) - 1, *texts[0]], []
        for k, t in enumerate(texts[1:]):
            marks = sorted(r.choice(np.arange(1, len(t) - 1), 3, replace=False)); questions = [order.pop() if order else int(r.integers(len(names))) for _ in range(2)]; asked += [len(t), len(marks), len(questions), *t, *marks, *questions]
            for q in questions: p = shares(w, h[:ends[0]], h[ends[k]:ends[k + 1]], marks, q, many[q]).astype("<f4"); reply += [len(p), *p.view("<u4")]
        out += [len(asked), *asked, len(reply), *reply]
    np.array(out, dtype="<u4").tofile(folder / "exam.u32")
