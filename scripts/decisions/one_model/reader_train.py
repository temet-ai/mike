"""Teaches the reader every question at once, from the practised encoder -> <out>.safetensors and <out>.json, which reader_pack.sh takes,
and beside the data what `mike decisions model-run` records: examples.json, scores.json and questions.json, and each answer in answers.json.
reader_train.py <folder of the encoder> <folder with data.jsonl and about.json> <out> [passes]
It holds 2 GB. While a deploy compiles on this machine (`pause`, scripts/lib/model-training.sh) it waits where it is."""
import collections, functools, hashlib, json, os, pathlib, random, sys, time

import mlx.core as mx, mlx.nn as nn, mlx.optimizers as optim, numpy as np
from mlx.utils import tree_flatten, tree_map, tree_unflatten

import reader_model

HOME = pathlib.Path.home() / ".local/share/mike/one-model"
PAD, LENGTHS, TOKENS_A_STEP = 50283, (96, 160, 256, 384, 512, 768, 1024), 8192
MOST_OF_AN_ANSWER, TAUGHT_COUNTS, TAUGHT_TO_THE_END, AS_A_NEW_QUESTION, SMOOTH = 800, 0.5, 0.35, 0.15, 0.03
QUESTIONS_LEARN, ENCODER_LEARNS, WARM = 8e-4, 1e-4, 150  # how quickly, and the steps until they do so in full
PUT_ASIDE, ASIDE_OF_AN_ANSWER, LOOKS = 12, 12, 10  # one session in 12 chooses the best moment, with up to 12 cases of an answer, looked at 10 times

SETS = {"outcome": "test", "label": "labelled"}  # what the two parts of the test are called in the record


class Cases:
    def __init__(self, folder):
        self.about = json.loads((folder / "about.json").read_text()); self.questions, self.answers, dynamic = self.about["questions"], self.about["answers"], set(self.about["dynamic"]); self.most = max(map(len, self.answers.values()))
        self.offers = [len(self.answers[q]) or self.most for q in self.questions]; number = {q: at for at, q in enumerate(self.questions)}; every, self.rng = collections.defaultdict(list), random.Random(7)
        with open(folder / "data.jsonl") as file:
            for line in map(json.loads, file):
                keys = line["keys"] if line["q"] in dynamic else self.answers[line["q"]]; aim = self.aim(line, keys)
                if aim: every[line["split"], line["n"]].append(dict(q=number[line["q"]], ids=(*line["shared"], *line["own"]), shared=len(line["shared"]), marks=[len(line["shared"]) + at for at in line["marks"]], aim=aim, counts=TAUGHT_COUNTS if line["shares"] else 1, **{k: line[k] for k in ("kind", "name", "said", "source", "group", "at")}))
        self.to_learn, self.taught, self.test, aside, few = collections.defaultdict(list), [], [], [], collections.Counter()
        for (split, _), shapes in every.items():
            case = shapes[0]
            if split == "taught": self.taught.append(shapes)
            elif split == "test": self.test.append(shapes)
            elif int(hashlib.sha256(case["group"].encode()).hexdigest(), 16) % PUT_ASIDE == 0: aside.append(shapes)
            else: self.to_learn[case["name"], case["said"]].append(shapes)
        self.aside = []
        for shapes in self.rng.sample(aside, len(aside)):
            few[shapes[0]["name"], shapes[0]["said"]] += 1
            if few[shapes[0]["name"], shapes[0]["said"]] <= ASIDE_OF_AN_ANSWER: self.aside.append(shapes)

    @staticmethod
    def aim(line, keys):
        if not line["shares"]: return [float(key == line["said"]) for key in keys] if line["said"] in keys else None
        shares = [line["shares"].get(key, 0.0) for key in keys]; return [share / sum(shares) for share in shares] if sum(shares) > 0.5 else None

    def a_pass(self, done):
        """Each case in one of its shapes, fewer of an answer that has many. What the larger model said comes mostly early, and a part of it to the end. The same text comes once for all it answers."""
        texts, chosen = collections.defaultdict(list), []
        for same in self.to_learn.values(): chosen += self.rng.sample(same, len(same) if len(same) <= MOST_OF_AN_ANSWER // 4 else min(len(same), round(MOST_OF_AN_ANSWER ** 0.25 * len(same) ** 0.75)))
        for shapes in chosen + self.rng.sample(self.taught, int(len(self.taught) * max(TAUGHT_TO_THE_END, 1 - done))):
            learned, new = [[s for s in shapes if (s["kind"] == "learned") == is_] for is_ in (True, False)]
            shape = self.rng.choice(new if new and (not learned or self.rng.random() < AS_A_NEW_QUESTION) else learned); texts[shape["shared"], shape["ids"]].append(shape)
        return self.steps([(ids, shared, asks) for (shared, ids), asks in texts.items()])

    def steps(self, texts):
        """Texts of about one length go together, as many as fit into a step."""
        self.rng.shuffle(texts); out = []
        for start in range(0, len(texts), 512):
            some, longest = [], 0
            for text in sorted(texts[start:start + 512], key=lambda text: len(text[0])):
                length = length_for(len(text[0]))
                if some and (length != longest or (len(some) + 1) * length > TOKENS_A_STEP): out.append(some); some = []
                some.append(text); longest = length
            if some: out.append(some)
        self.rng.shuffle(out); return out


def length_for(tokens): return next(length for length in LENGTHS if length >= tokens)
def rounded_up(n, to): return -(-max(1, n) // to) * to


def batch(texts, most):
    """texts: (ids, how many of them are shared, what is asked about them) -> arrays. Sizes are rounded up, so that few programs are compiled."""
    length = length_for(max(len(ids) for ids, _, _ in texts)); asks = [(at, ask) for at, (_, _, of) in enumerate(texts) for ask in of]; A, M = rounded_up(len(asks), 16), rounded_up(max(len(ask["marks"]) for _, ask in asks), 13)
    ids, block = np.full((len(texts), length), PAD, np.int32), np.zeros((len(texts), length), np.int32); text, question, start, marked = (np.zeros(A, np.int32) for _ in range(4)); marks, counts, aim = np.full((A, M), -1, np.int32), np.zeros(A, np.float32), np.zeros((A, max(most, M)), np.float32)
    for at, (numbers, shared, _) in enumerate(texts): ids[at, :len(numbers)] = numbers; block[at, :shared] = reader_model.SHARED; block[at, shared:len(numbers)] = reader_model.OWN
    for at, (of, ask) in enumerate(asks): text[at], question[at], start[at], marked[at], counts[at] = of, ask["q"], ask["shared"], bool(ask["marks"]), ask["counts"]; marks[at, :len(ask["marks"])] = ask["marks"]; aim[at, :len(ask["aim"])] = ask["aim"]
    return [mx.array(x) for x in (ids, block, text, question, start, marks, marked, aim, counts)]


def in_half(weights): return tree_map(lambda x: x.astype(mx.bfloat16) if x.dtype == mx.float32 else x, weights)


class Training:
    def __init__(self, encoder, cases):
        self.cases = cases; self.reader = reader_model.start(encoder, len(cases.questions), cases.most); self.weights = self.reader.trainable_parameters(); self.offers = mx.array(cases.offers); self.best, self.kept, self.done = 9.0, {}, 0.0
        both = [optim.AdamW(learning_rate=0.0, weight_decay=0.01, bias_correction=True) for _ in range(2)]; self.rates = list(zip(both, (QUESTIONS_LEARN, ENCODER_LEARNS))); self.learn = optim.MultiOptimizer(both, [lambda name, _: name.split(".")[0] not in reader_model.ENCODER]); self.learn.init(self.weights)
        self.ahead = functools.partial(mx.compile, inputs=mx.random.state, outputs=mx.random.state)(self.cost_and_change)

    def scores(self, ids, block, text, question, start, marks, marked):
        fixed, there = [x.astype(mx.float32) for x in self.reader.answer(self.reader.read(ids, block)[text], block[text], start, question, marks)]; fixed = mx.where(mx.arange(fixed.shape[1])[None] < self.offers[question][:, None], fixed, -1e9)
        most = max(fixed.shape[1], there.shape[1]); wide = lambda x: mx.pad(x, [(0, 0), (0, most - x.shape[1])], constant_values=-1e9); return mx.where(marked[:, None] > 0, wide(there), wide(fixed))

    def cost(self, weights, *asked):
        *asked, aim, counts = asked; self.reader.update(in_half(weights)); scores = self.scores(*asked); open_ = scores > -1e8; aim = aim[:, :scores.shape[1]] * (1 - SMOOTH) + SMOOTH * open_ / mx.maximum(open_.sum(-1, keepdims=True), 1)
        return -((mx.maximum(scores - mx.logsumexp(scores, -1, keepdims=True), -30.0) * aim).sum(-1) * counts).sum() / counts.sum()

    def cost_and_change(self, weights, *asked): cost, change = mx.value_and_grad(self.cost)(weights, *asked); return cost, optim.clip_grad_norm(change, 1.0)[0]

    def step(self, texts, at):
        for each, most in self.rates: each.learning_rate = most * min(1, (at + 1) / WARM) * max(0.02, 1 - self.done)
        cost, change = self.ahead(self.weights, *batch(texts, self.cases.most)); self.weights = self.learn.apply_gradients(change, self.weights); mx.eval(cost, self.weights, self.learn.state); return cost.item()

    def shares(self, asks):
        self.reader.eval(); self.reader.update(self.weights); out = [None] * len(asks); order = sorted(range(len(asks)), key=lambda at: len(asks[at]["ids"]))
        for start in range(0, len(order), 16):
            wait_for_builds(); part = order[start:start + 16]; got = np.array(mx.softmax(self.scores(*batch([(asks[at]["ids"], asks[at]["shared"], [asks[at]]) for at in part], self.cases.most)[:7]), -1))
            for row, at in enumerate(part): out[at] = got[row][:len(asks[at]["aim"])]
        self.reader.train(); return out

    def look(self):
        """What the cases put aside cost, every question counting alike. The best version so far is kept."""
        asks = [next((s for s in shapes if s["kind"] == "learned"), shapes[0]) for shapes in self.cases.aside]; each, right = collections.defaultdict(list), 0
        for ask, got in zip(asks, self.shares(asks)): aim = int(np.argmax(ask["aim"])); each[ask["name"]].append(min(3.0, -np.log(got[aim] + 1e-9))); right += int(got.argmax()) == aim
        cost = float(np.mean([np.mean(of) for of in each.values()])) if each else 0.0
        if cost < self.best: self.best, self.kept = cost, {name: mx.array(x) for name, x in tree_flatten(self.weights)}; mx.eval(self.kept)
        return f"put aside: {right} of {len(asks)} right, cost {cost:.3f}"

    def run(self, passes):
        total, at, began = max(1, int(len(self.cases.a_pass(0)) * passes)), 0, time.time()
        while at < total:
            for texts in self.cases.a_pass(self.done):
                wait_for_builds(); cost = self.step(texts, at); at += 1; self.done = at / total
                if at % max(1, total // LOOKS) == 0: print(f"{time.time() - began:5.0f} s  {at} of {total}  cost {cost:.3f}  {self.look()}", flush=True)
                if at >= total: break
        self.look(); self.weights = tree_unflatten(list(self.kept.items()))

    def scored(self):
        """Tonight's test in the figures mike records of a training: by question, how many cases, how many right, and how many the commonest answer would get."""
        asks = [ask for shapes in self.cases.test for ask in shapes if ask["kind"] == "learned"]; by, each = collections.defaultdict(lambda: [0, 0, collections.Counter()]), {}
        for ask, got in zip(asks, self.shares(asks)): aim, said = int(np.argmax(ask["aim"])), int(got.argmax()); of = by[SETS[ask["source"]], ask["name"]]; of[0] += 1; of[1] += aim == said; of[2][ask["said"]] += 1; each[ask["at"]] = dict(right=aim == said, p=[round(float(share), 4) for share in got])
        questions = [dict(set=which, question=name, cases=n, always_the_same=max(answers.values()), after=right) for (which, name), (n, right, answers) in sorted(by.items())]; total = lambda which, key: sum(q[key] for q in questions if q["set"] == which)
        return {f"after_{which}": dict(right=total(which, "after"), cases=total(which, "cases"), always_the_same=total(which, "always_the_same")) for which in SETS.values()}, questions, each


def builds():
    """Is a deploy compiling that asked for room? One that has ended without saying so does not count."""
    try: os.kill(int((HOME / "pause").read_text()), 0); return True
    except PermissionError: return True
    except (FileNotFoundError, ProcessLookupError, ValueError): return False


def wait_for_builds():
    if not builds(): return
    (HOME / "held").touch()
    while builds(): time.sleep(1)
    (HOME / "held").unlink(missing_ok=True)


def main(encoder, folder, out, passes=5):
    random.seed(7), mx.random.seed(7), mx.set_cache_limit(1 << 30); folder, out = pathlib.Path(folder), pathlib.Path(out); cases = Cases(folder); training = Training(encoder, cases); training.run(float(passes)); scores, questions, each = training.scored()
    mx.save_safetensors(f"{out}.safetensors", dict(tree_flatten(training.weights))); learned = collections.Counter(shapes[0]["source"] for same in cases.to_learn.values() for shapes in same); told = dict(outcomes=learned["outcome"], labels=learned["label"], taught=len(cases.taught), questions=len(cases.questions) - 1)
    for name, what in ((f"{out}.json", dict(cases.about, name=out.name, config=training.reader.config)), (folder / "examples.json", told), (folder / "scores.json", scores), (folder / "questions.json", questions), (folder / "answers.json", each)): pathlib.Path(name).write_text(json.dumps(what))
    print(json.dumps(scores))


if __name__ == "__main__": main(*sys.argv[1:])
