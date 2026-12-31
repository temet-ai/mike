"""Teach the model what proved right. One example at a time, only the answer's word counts. Saves often and goes on where it stopped.
train.py [--steps N to stop early]"""
import argparse, json, math, pathlib, time
import live_first
import mlx.core as mx, mlx.nn as nn, mlx.optimizers as optim
from mlx.utils import tree_flatten, tree_map, tree_unflatten
from mlx_lm import load
from mlx_lm.tuner.trainer import grad_checkpoint
from mlx_lm.tuner.utils import linear_to_lora_layers
ap = argparse.ArgumentParser(); ap.add_argument("--steps", type=int, default=0); a = ap.parse_args()
root = pathlib.Path.home()/".local/share/mike/one-model"; out = root/"adapter"; out.mkdir(exist_ok=True)
live = live_first.for_run(root, "train")
TOGETHER, RATE, SAVE, LONGEST, CHECK = 8, 2e-5, 200, 9000, 800
LORA = dict(rank=16, scale=2.0, dropout=0.0, keys=[f"self_attn.{k}_proj" for k in "qkvo"] + [f"mlp.{k}_proj" for k in ("gate", "up", "down")])
mx.set_cache_limit(256 << 20); mx.random.seed(18)
model, tok = load(str(root/"start-4bit")); model.freeze(); linear_to_lora_layers(model, len(model.layers), LORA); grad_checkpoint(model.layers[0]); model.train()
json.dump(dict(fine_tune_type="lora", num_layers=len(model.layers), lora_parameters=LORA), open(out/"adapter_config.json", "w"))
rows = [json.loads(l)["messages"] for l in open(root/"data"/"train.jsonl")]; unseen = [json.loads(l)["messages"] for l in open(root/"data"/"valid.jsonl")]
total = len(rows)
def rate(step): return RATE * min(1, (step + 1) / 400) * (0.05 + 0.95 * 0.5 * (1 + math.cos(math.pi * step / total)))
opt = optim.AdamW(learning_rate=RATE, weight_decay=0.0); step, saved = 0, out/"state.json"
if saved.exists():
    step = json.load(open(saved))["step"]; model.load_weights(str(out/"adapters.safetensors"), strict=False)
    opt.init(model.trainable_parameters()); opt.state = tree_unflatten(list(mx.load(str(out/"optimizer.safetensors")).items())); print("going on from", step, flush=True)
def loss(model, ids, word):
    h = model.model(ids)[:, -1]
    logits = model.model.embed_tokens.as_linear(h) if model.args.tie_word_embeddings else model.lm_head(h)
    return nn.losses.cross_entropy(logits.astype(mx.float32), word, reduction="mean")
graded = nn.value_and_grad(model, loss); held, run, skipped, t0, first = None, [], 0, time.time(), step; best = json.load(open(saved)).get("least", 9.0) if saved.exists() else 9.0
def save():
    mx.save_safetensors(str(out/"adapters.new.safetensors"), dict(tree_flatten(model.trainable_parameters()))); (out/"adapters.new.safetensors").replace(out/"adapters.safetensors")
    mx.save_safetensors(str(out/"optimizer.new.safetensors"), dict(tree_flatten(opt.state))); (out/"optimizer.new.safetensors").replace(out/"optimizer.safetensors")
    (out/"state.new").write_text(json.dumps(dict(step=step, least=best))); (out/"state.new").replace(saved)
def asked(talk): return mx.array(tok.apply_chat_template(talk[:2], add_generation_prompt=True))[None], mx.array([tok.encode(talk[2]["content"], add_special_tokens=False)[0]])
def check():
    """A few cases it is sure and wrong about must not decide: one case costs at most what a 5% chance of the right word costs."""
    global best
    model.eval(); lost, right = [], 0
    for talk in unseen:
        ids, word = asked(talk)
        if ids.shape[1] > LONGEST: continue
        live.make_room()
        h = model.model(ids)[:, -1]; z = (model.model.embed_tokens.as_linear(h) if model.args.tie_word_embeddings else model.lm_head(h)).astype(mx.float32)
        lost.append(min(nn.losses.cross_entropy(z, word).item(), -math.log(0.05))); right += int(mx.argmax(z[0]).item() == word.item())
    model.train(); now = sum(lost) / len(lost); print(f"{time.strftime('%H:%M:%S')} {step} unseen cases: right {right} of {len(lost)}, cost {now:.3f}, least so far {min(best, now):.3f}", flush=True)
    if now < best:
        best = now; (out.parent/"best").mkdir(exist_ok=True); mx.save_safetensors(str(out.parent/"best"/"adapters.safetensors"), dict(tree_flatten(model.trainable_parameters()))); (out.parent/"best"/"adapter_config.json").write_text((out/"adapter_config.json").read_text())
if best == 9.0: check()
while step < total and not (a.steps and step - first >= a.steps):
    talk = rows[step]; ids = tok.apply_chat_template(talk[:2], add_generation_prompt=True); word = tok.encode(talk[2]["content"], add_special_tokens=False)[0]
    if len(ids) <= LONGEST:
        live.make_room()
        l, g = graded(model, mx.array(ids)[None], mx.array([word])); held = g if held is None else tree_map(mx.add, held, g); live.evaluate(mx.eval, l, held); run.append(l.item())
    else: skipped += 1
    step += 1
    if step % TOGETHER == 0 and held is not None:
        g, _ = optim.clip_grad_norm(tree_map(lambda x: x / TOGETHER, held), 1.0); opt.learning_rate = rate(step); opt.update(model, g); mx.eval(model.trainable_parameters(), opt.state); held = None
    if step % 40 == 0: print(f"{time.strftime('%H:%M:%S')} {step} of {total}  loss {sum(run[-200:])/max(1,len(run[-200:])):.3f}  {(time.time()-t0)/(step-first):.2f} s each  most memory {mx.get_peak_memory()/2**30:.1f} GB  too long {skipped}", flush=True)
    if step % CHECK == 0: check()
    if step % SAVE == 0 and step % TOGETHER == 0: save()
    if step % TOGETHER == 0 and step < total and (root/"pause").exists(): save(); print("a build needs the memory, saved at", step, flush=True); raise SystemExit(75)
if step >= total: check()
if held is None or step >= total: save()
print("done at", step, flush=True)
