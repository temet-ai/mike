"""loss and rightness on the held-back valid cases plus a fixed slice of the test. check.py <model> [adapter folder]"""
import json, pathlib, random, sys, time
import mlx.core as mx, mlx.nn as nn
from mlx_lm import load
root = pathlib.Path.home()/".local/share/mike/one-model"; mx.set_cache_limit(256 << 20)
model, tok = load(str(root/sys.argv[1]), adapter_path=str(root/sys.argv[2]) if len(sys.argv) > 2 else None)
test = [json.loads(l) for l in open(root/"data"/"test.jsonl")]; by = {}
for r in test: by.setdefault((r["point"], r["axis"]), []).append(r)
some = [r for q in sorted(by) for r in random.Random(3).sample(by[q], min(4, len(by[q])))]
right = 0; lost = 0.0; t = time.time()
for r in some:
    talk = r["messages"]; h = model.model(mx.array(tok.apply_chat_template(talk[:2], add_generation_prompt=True))[None])[:, -1]
    z = (model.model.embed_tokens.as_linear(h) if model.args.tie_word_embeddings else model.lm_head(h)).astype(mx.float32)
    w = tok.encode(talk[2]["content"], add_special_tokens=False)[0]; lost += nn.losses.cross_entropy(z, mx.array([w])).item(); right += int(mx.argmax(z[0]).item() == w)
print(f"{' '.join(sys.argv[1:])}: right {right} of {len(some)}, loss {lost/len(some):.3f}, {time.time()-t:.0f} s", flush=True)
