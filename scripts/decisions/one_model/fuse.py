"""start + the best adapter in full precision, one shard at a time. fuse.py <adapter folder> <out folder>"""
import json, pathlib, shutil, sys
import mlx.core as mx
root = pathlib.Path.home()/".local/share/mike/one-model"; start, out = root/"start", root/sys.argv[2]; out.mkdir(exist_ok=True); mx.set_cache_limit(256 << 20)
scale = json.load(open(root/sys.argv[1]/"adapter_config.json"))["lora_parameters"]["scale"]; lora = mx.load(str(root/sys.argv[1]/"adapters.safetensors")); used = set()
for shard in sorted(set(json.load(open(start/"model.safetensors.index.json"))["weight_map"].values())):
    weights = mx.load(str(start/shard))
    for name in list(weights):
        layer = name.removesuffix(".weight")
        if layer + ".lora_a" in lora:
            a, b, w = lora[layer+".lora_a"].astype(mx.float32), lora[layer+".lora_b"].astype(mx.float32), weights[name]
            weights[name] = (w.astype(mx.float32) + scale * (b.T @ a.T)).astype(w.dtype); mx.eval(weights[name]); used |= {layer+".lora_a", layer+".lora_b"}
    mx.save_safetensors(str(out/shard), weights, metadata={"format": "pt"}); del weights; mx.clear_cache()
assert used == set(lora), sorted(set(lora) - used)[:3]
for f in start.iterdir():
    if f.suffix != ".safetensors" and f.is_file(): shutil.copy(f, out)
print("fused", len(used)//2, "layers")
