"""how often a model is right on the test, per question. score.py <model> [adapter]"""
import collections, json, pathlib, sys, time
import mlx.core as mx
from mlx_lm import load
root = pathlib.Path.home()/".local/share/mike/one-model"
model, tok = load(sys.argv[1], adapter_path=(sys.argv[2:3] or [""])[0] or None)
rows = [json.loads(l) for l in open(root/"data"/((sys.argv[4:5] or ["test"])[0] + ".jsonl"))]; most = int(sys.argv[3]) if len(sys.argv) > 3 else 40
by = collections.defaultdict(list)
for r in rows: by[r["point"], r["axis"]].append(r)
out, all_right, all_common, n, t0 = [], 0, 0, 0, time.time()
for q, of in sorted(by.items()):
    if (root/"pause").exists(): sys.exit(75)
    of = of[-most:]; offered = sorted({r["messages"][2]["content"] for r in by[q]}); right, sure = 0, []
    for r in of:
        text = r["messages"][1]["content"]; is_yes = text.endswith("Answer yes or no.")
        words = ["yes", "no"] if is_yes else [l.split(".", 1)[0] for l in text.rsplit("\nOptions:\n", 1)[-1].splitlines() if "." in l[:3]]
        ids = tok.apply_chat_template(r["messages"][:2], add_generation_prompt=True)
        logits = model(mx.array(ids)[None])[0, -1]; got = logits[mx.array([tok.encode(w, add_special_tokens=False)[0] for w in words])]
        p = mx.softmax(got.astype(mx.float32)); at = int(mx.argmax(p)); right += words[at] == r["messages"][2]["content"]
    common = max(collections.Counter(r["messages"][2]["content"] for r in of).values())
    n += len(of); all_right += right; all_common += common; out.append(dict(q="/".join(q), n=len(of), right=right, common=common)); print(f"{'/'.join(q):52} {right:3} of {len(of):3}   always the same {common:3}", flush=True)
print(f"ALL {all_right} of {n}, always the same {all_common}, {time.time()-t0:.0f} s")
json.dump(out, open(root/f"score-{int(t0)}.json", "w"))
