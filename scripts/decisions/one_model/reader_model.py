"""The reader for training, in MLX: an encoder in the shape of ModernBERT (Ettin) that reads the facts once, and for each question two learned looks at what was read. reader_engine.py writes the same for the engine, and says how a page looks."""
import json, pathlib

import mlx.core as mx, mlx.nn as nn

FILLING, SHARED, OWN = 0, 1, 2  # what a token stands in; an own part also sees the shared facts, and nobody else sees it


class Layer(nn.Module):
    def __init__(self, config, at):
        super().__init__(); width, inner = config["hidden_size"], config["intermediate_size"]; self.heads = config["num_attention_heads"]; self.sees_all = at % config["global_attn_every_n_layers"] == 0
        self.turn = config["global_rope_theta" if self.sees_all else "local_rope_theta"]; linear = lambda a, b: nn.Linear(a, b, bias=False); norm = lambda: nn.LayerNorm(width, eps=1e-5, bias=False)
        if at: self.attn_norm = norm()  # the first layer reads what emb_norm has already normed
        self.Wqkv, self.Wo, self.mlp_norm, self.Wi, self.Wm, self.drop = linear(width, 3 * width), linear(width, width), norm(), linear(width, 2 * inner), linear(inner, width), nn.Dropout(0.1)

    def __call__(self, x, wide, near):
        texts, length, width = x.shape; each = width // self.heads
        q, k, v = [part.reshape(texts, length, self.heads, each).swapaxes(1, 2) for part in mx.split(self.Wqkv(self.attn_norm(x) if "attn_norm" in self else x), 3, -1)]
        q, k = [mx.fast.rope(part, each, traditional=False, base=self.turn, scale=1.0, offset=0) for part in (q, k)]
        seen = mx.fast.scaled_dot_product_attention(q, k, v, scale=each ** -0.5, mask=wide if self.sees_all else near); x = x + self.drop(self.Wo(seen.swapaxes(1, 2).reshape(texts, length, width)))
        up, gate = mx.split(self.Wi(self.mlp_norm(x)), 2, -1); return x + self.drop(self.Wm(nn.gelu(up) * gate))


class Reader(nn.Module):
    def __init__(self, config, questions, most_answers):
        super().__init__(); width = config["hidden_size"]; self.reach = config["local_attention"] // 2; norm = lambda: nn.LayerNorm(width, eps=1e-5, bias=False)
        self.emb, self.emb_norm, self.norm = nn.Embedding(config["vocab_size"], width), norm(), norm(); self.layers = [Layer(config, at) for at in range(config["num_hidden_layers"])]
        self.look, self.pool, self.mark, self.drop = nn.Linear(width, width, bias=False), nn.Linear(6 * width, width), nn.Linear(2 * width, width), nn.Dropout(0.1)
        self.asks = mx.random.normal((questions, 2, width)) * 0.5; self.answers = mx.random.normal((questions, most_answers, width)) * 0.02; self.lean = mx.zeros((questions, most_answers)); self.marked = mx.random.normal((questions, width)) * 0.02

    def read(self, ids, block):
        at = mx.arange(ids.shape[1]); mine, other = block[:, :, None], block[:, None, :]; own = (mine == other) & (other != FILLING); near = own & (mx.abs(at[:, None] - at[None]) <= self.reach)[None]
        wide = own | ((other == SHARED) & (mine != FILLING)); x = self.emb_norm(self.emb(ids))
        for layer in self.layers: x = layer(x, wide[:, None], near[:, None])
        return self.norm(x)

    def answer(self, read, block, start, question, marks):
        """What speaks for each answer the question has, and for each answer marked in the text. start: where the own part begins. marks: -1 where there is none."""
        width = read.shape[-1]; mine = (block == block.max(1, keepdims=True))[..., None].astype(read.dtype); first = mx.take_along_axis(read, start[:, None, None], 1)[:, 0]; mean = (read * mine).sum(1) / mine.sum(1)
        looks = self.look(read) @ self.asks[question].swapaxes(1, 2) * width ** -0.5 + mx.where(block != FILLING, 0.0, -1e9)[..., None]; one, two = [(read * share).sum(1) for share in mx.split(mx.softmax(looks, 1), 2, -1)]
        seen = self.drop(nn.gelu(self.pool(mx.concatenate([first, mean, one, two, mx.abs(one - two), one * two], -1)))); fixed = (self.answers[question] @ seen[..., None])[..., 0] + self.lean[question]
        at = mx.take_along_axis(read, mx.maximum(marks, 0)[..., None], 1); there = self.drop(nn.gelu(self.mark(mx.concatenate([at, mx.broadcast_to(one[:, None], at.shape)], -1))))
        return fixed, mx.where(marks >= 0, (there * self.marked[question][:, None]).sum(-1), -1e9)


ENCODER = ("emb", "emb_norm", "layers", "norm")  # what practice changes; the rest belongs to the questions


def start(folder, questions, most_answers):
    """A reader with the practised encoder of the folder (config.json, encoder.safetensors), which knows no question yet."""
    config = json.loads((pathlib.Path(folder) / "config.json").read_text()); reader = Reader(config, questions, most_answers); reader.config = config; weights = mx.load(str(pathlib.Path(folder) / "encoder.safetensors"))
    wrong = {name for name in weights if name.split(".")[0] not in ENCODER}; assert weights and not wrong, f"not an encoder: {sorted(wrong)[:3]}"
    reader.load_weights(list(weights.items()), strict=False); mx.eval(reader.parameters()); return reader
