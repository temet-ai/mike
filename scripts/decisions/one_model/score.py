"""how often a model is right on the test, per question. score.py <model> [adapter] [cases of a question] [test or labelled]
Each question's line is kept in before-<set>.done or after-<set>.done until all are scored, so it goes on where it stopped."""
import collections, json, pathlib, re, sys, time
import live_first
root = pathlib.Path.home()/".local/share/mike/one-model"
live = live_first.for_run(root, "score")
model_at, adapter, most, which = (sys.argv[1:] + ["", "", "40", "test"][len(sys.argv) - 1:])[:4]
LINE = re.compile(r"^(\S+)\s+(\d+) of\s+(\d+)\s+always the same\s+(\d+)$")
kept = root/f"{'after' if adapter else 'before'}-{which}.done"
done = {m[1]: m for m in map(LINE.match, kept.read_text().splitlines() if kept.exists() else []) if m}
by = collections.defaultdict(list)
for r in map(json.loads, open(root/"data"/f"{which}.jsonl")): by[r["point"] + "/" + r["axis"]].append(r)
def each_answer(of, most):
    """The newest cases, one of each answer in turn, so always saying the same does not pass for knowing."""
    turns = collections.Counter(); ranked = []
    for r in reversed(of): said = r["messages"][2]["content"]; ranked.append((turns[said], len(ranked), r)); turns[said] += 1
    return [r for _, _, r in sorted(ranked, key=lambda x: x[:2])[:most]]
def loaded():
    global mx, model, tok
    import mlx.core as mx
    from mlx_lm import load
    mx.set_cache_limit(256 << 20); model, tok = load(model_at, adapter_path=adapter or None)
def is_right(r):
    live.make_room()
    if (root/"pause").exists(): sys.exit(75)
    text = r["messages"][1]["content"]; is_yes = text.endswith("Answer yes or no.")
    words = ["yes", "no"] if is_yes else [l.split(".", 1)[0] for l in text.rsplit("\nOptions:\n", 1)[-1].splitlines() if "." in l[:3]]
    ids = tok.apply_chat_template(r["messages"][:2], add_generation_prompt=True)
    h = model.model(mx.array(ids)[None])[:, -1]; logits = (model.model.embed_tokens.as_linear(h) if model.args.tie_word_embeddings else model.lm_head(h))[0]; got = logits[mx.array([tok.encode(w, add_special_tokens=False)[0] for w in words])]
    return words[int(mx.argmax(got.astype(mx.float32)))] == r["messages"][2]["content"]
all_right, all_common, n, t0 = 0, 0, 0, time.time()
if set(by) - set(done): loaded()
for q, of in sorted(by.items()):
    if q in done: line = done[q][0]; right, cases, common = map(int, done[q].groups()[1:])
    else:
        of = each_answer(of, int(most)); cases, right = len(of), sum(map(is_right, of)); common = max(collections.Counter(r["messages"][2]["content"] for r in of).values())
        line = f"{q:52} {right:3} of {cases:3}   always the same {common:3}"
        with open(kept, "a") as out: out.write(line + "\n")
    n += cases; all_right += right; all_common += common; print(line, flush=True)
print(f"ALL {all_right} of {n}, always the same {all_common}, {time.time()-t0:.0f} s"); kept.unlink(missing_ok=True)
