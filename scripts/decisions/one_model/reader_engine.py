"""Writes a trained reader as the server loads it: reader_engine.py <weights.safetensors> <its .json> <folder> [lengths]

For each page length, a multiple of 64 tokens, one Core ML program that runs wholly on the Neural Engine. Beside them the
word table, the weights that turn a reading into answers, and what the reader knows.

A program has one input, "page" [1, tokens, 1, row], with a row for each token (width is the encoder's, 256 for 17M):
  width  the word vector, its norm already applied
     64  cosines and 64 sines of the token's place in the whole-text layers
      8  its own text number: 100 in that channel, else 0. Text 0 is the shared one
      8  who may see it in the whole-text layers: 0 in the channel of a text that may, else -1
      8  the same for the near layers, where a text sees only itself
         and nothing, up to a multiple of 32
A row of padding is 0 but for the -1s. The output is "read" [1, width, 1, tokens].

What makes it quick on the engine:
  - Linear layers are 1x1 convolutions, and the width is in the channel axis, as the engine keeps it.
  - Each head is an operation of its own. A score table of all heads is over the 2 MB of the engine's working memory. Above
    512 tokens the whole-text layers also score the page in two halves.
  - Who may see whom is part of the multiplication: a hidden token's score comes out 100 lower. No mask is added.
  - Nothing is left for the processor. The table of words was, and took a fifth of the time."""
import concurrent.futures, json, pathlib, shutil, sys

import coremltools as ct
import numpy as np
from coremltools.converters.mil import Builder as mb
from coremltools.converters.mil.mil import types
from safetensors.numpy import load_file

import reader_exam

f16 = np.float16
HEAD, CODES = 64, 8
LENGTHS = list(range(64, 1025, 64))
WHOLE_AT_ONCE = 512
ANSWERING = ("look", "asks", "pool", "answers", "lean", "mark", "marked")
TOLD = ("questions", "answers", "dynamic", "worded", "tokens", "same")  # mike refuses a reader that lacks one of these
START, END = 50281, 50282


def row_of(width): return -(-(width + 2 * HEAD + 3 * CODES) // 32) * 32
def conv(x, weight): return mb.conv(x=x, weight=weight.astype(f16)[:, :, None, None], pad_type="valid")
def norm(x): return mb.layer_norm(x=x, axes=[1], epsilon=f16(1e-5))
def join(*parts): return mb.concat(values=list(parts), axis=1)


def attend(q, k, v, edge=None):
    """q [1, C, G, asking], k [1, C, G, seen], v [1, 64, G, seen] -> [1, 64, G, asking]"""
    scores = mb.einsum(values=(mb.transpose(x=k, perm=[0, 3, 2, 1]), q), equation="nchw,nwhu->nchu")
    if edge is not None: scores = mb.add(x=scores, y=edge)
    return mb.einsum(values=(v, mb.softmax(x=scores, axis=1)), equation="nchw,nwhu->nchu")


def with_neighbours(t, length, reach):
    """[1, C, 1, length] -> [1, C, blocks, 3 * reach]: each block of tokens with the one before and the one after it."""
    channels = t.shape[1]
    t = mb.pad(x=t, pad=[0, 0, 0, 0, 0, 0, reach, reach], mode="constant", constant_val=f16(0))
    shifted = [mb.slice_by_size(x=t, begin=[0, 0, 0, at], size=[1, channels, 1, length]) for at in (0, reach, 2 * reach)]
    return mb.concat(values=[mb.reshape(x=s, shape=[1, channels, length // reach, reach]) for s in shifted], axis=3)


def edges(length, reach, in_blocks):
    """What keeps a near layer to `reach` tokens on each side; None when the whole page is within reach."""
    if in_blocks:
        block = np.arange(length // reach)
        seen = np.arange(3 * reach)[:, None, None] + (block[None, :, None] - 1) * reach
        asking = (block[:, None] * reach + np.arange(reach)[None])[None]
        return np.where((seen >= 0) & (seen < length) & (np.abs(seen - asking) <= reach), 0, -4e4).astype(f16)[None]
    if length <= reach: return None
    at = np.arange(length)
    return np.where(np.abs(at[:, None] - at[None]) <= reach, 0, -4e4).astype(f16)[None, :, None]


def program(weights, config, length):
    layers, inner, reach = config["num_hidden_layers"], config["intermediate_size"], config["local_attention"] // 2
    width, count = config["hidden_size"], config["num_attention_heads"]
    assert width == count * HEAD and length % reach == 0
    row = row_of(width)
    in_blocks = length > 2 * reach
    edge = edges(length, reach, in_blocks)
    angle = np.arange(length)[None] / config["local_rope_theta"] ** (np.arange(0, HEAD, 2)[:, None] / HEAD)
    near_turn = [np.tile(f(angle), (2, 1))[None, :, None].astype(f16) for f in (np.cos, np.sin)]
    # Turning a vector by its token's place needs a second copy with its halves swapped and one of them negative.
    # The convolution gives that copy when its rows are swapped and negated here.
    halves = np.concatenate([np.arange(HEAD // 2, HEAD), np.arange(HEAD // 2)])
    swapped = np.concatenate([head * HEAD + halves for head in range(count)])
    sign = np.tile(np.repeat([-1.0, 1.0], HEAD // 2), count)[:, None]

    @mb.program(input_specs=[mb.TensorSpec(shape=(1, length, 1, row), dtype=types.fp16)], opset_version=ct.target.macOS15)
    def read(page):
        sizes = [width, HEAD, HEAD, CODES, CODES, CODES, row - width - 2 * HEAD - 3 * CODES]
        x, cos, sin, own, whole_seen, near_seen, _ = mb.split(x=mb.transpose(x=page, perm=[0, 3, 2, 1]), split_sizes=sizes, axis=1)
        for n in range(layers):
            at = f"layers.{n}."
            whole = n % config["global_attn_every_n_layers"] == 0
            # A norm's gain is multiplied into the weights behind it.
            gain = weights[at + "attn_norm.weight"][None] if n else 1
            h = norm(x) if n else x
            to_q, to_k, to_v = np.split(weights[at + "Wqkv.weight"] * gain, 3)
            turn = (cos, sin) if whole else near_turn

            def heads(w): return mb.split(x=conv(h, w), num_splits=count, axis=1)
            def turned(w):
                pairs = zip(heads(w), heads(w[swapped] * sign))
                return [mb.add(x=mb.mul(x=a, y=turn[0]), y=mb.mul(x=b, y=turn[1])) for a, b in pairs]

            out = []
            for q, k, v in zip(turned(to_q * HEAD ** -0.5), turned(to_k), heads(to_v)):
                q, k = join(q, own), join(k, whole_seen if whole else near_seen)
                if whole and length > WHOLE_AT_ONCE:
                    out.append(mb.concat(values=[attend(half, k, v) for half in mb.split(x=q, num_splits=2, axis=3)], axis=3))
                elif whole:
                    out.append(attend(q, k, v))
                elif in_blocks:
                    q = mb.reshape(x=q, shape=[1, HEAD + CODES, length // reach, reach])
                    seen = attend(q, with_neighbours(k, length, reach), with_neighbours(v, length, reach), edge)
                    out.append(mb.reshape(x=seen, shape=[1, HEAD, 1, length]))
                else:
                    out.append(attend(q, k, v, edge))
            x = mb.add(x=x, y=conv(join(*out), weights[at + "Wo.weight"]))
            h = norm(x)
            gate, up = np.split(weights[at + "Wi.weight"] * weights[at + "mlp_norm.weight"][None], [inner])
            x = mb.add(x=x, y=conv(mb.mul(x=mb.gelu(x=conv(h, gate)), y=conv(h, up)), weights[at + "Wm.weight"]))
        return mb.mul(x=norm(x), y=weights["norm.weight"].astype(f16)[None, :, None, None], name="read")

    return ct.convert(read, minimum_deployment_target=ct.target.macOS15, compute_precision=ct.precision.FLOAT16,
                      compute_units=ct.ComputeUnit.CPU_AND_NE, skip_model_load=True)


def word_table(weights):
    """The word vectors with their layer norm applied, which the server copies into a page."""
    table = weights["emb.weight"].astype(np.float32)
    table = table - table.mean(1, keepdims=True)
    return (table / np.sqrt((table ** 2).mean(1, keepdims=True) + 1e-5) * weights["emb_norm.weight"][None]).astype(f16)


def write_program(job):
    weights, config, folder, length = job
    package, compiled = folder / f"read{length}.mlpackage", folder / f"read{length}.mlmodelc"
    program(load_file(weights), config, length).save(str(package))
    ct.models.utils.compile_model(str(package), str(compiled))
    shutil.rmtree(package)


def main(weights, about, folder, lengths=None):
    lengths, folder = [int(n) for n in lengths.split(",")] if lengths else LENGTHS, pathlib.Path(folder)
    all_weights, about, name = load_file(weights), json.loads(pathlib.Path(about).read_text()), pathlib.Path(weights).stem
    lacks = [k for k in (*TOLD, "config") if k not in about]
    if lacks: sys.exit(f"{name}.json does not say: {', '.join(lacks)}")
    word_table(all_weights).tofile(folder / "words.f16")
    answering = {k: v.astype(np.float32) for k, v in all_weights.items() if k.split(".")[0] in ANSWERING}
    for k, v in answering.items(): v.tofile(folder / f"{k}.f32")
    (folder / "answers.json").write_text(json.dumps({k: list(v.shape) for k, v in answering.items()}))
    with concurrent.futures.ProcessPoolExecutor(3) as pool:
        list(pool.map(write_program, [(weights, about["config"], folder, n) for n in lengths]))
    reader_exam.write({k: v.astype(np.float64) for k, v in all_weights.items()}, about, folder)
    told = {"start": START, "end": END, **{k: about[k] for k in TOLD}}
    told |= {"name": name, "lengths": lengths, "turn": about["config"]["global_rope_theta"]}
    (folder / "reader.json").write_text(json.dumps(told))


if __name__ == "__main__": main(*sys.argv[1:])
