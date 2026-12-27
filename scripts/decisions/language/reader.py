"""One frozen head and a low-rank refit of the same clean local base."""
import hashlib
import os
import time
from pathlib import Path

from cohort import ROOT, Unavailable

# Must precede torch/transformers imports, including inside the test process.
for name in ("OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS", "OMP_NUM_THREADS"):
    os.environ[name] = "1"
os.environ.update(CUDA_VISIBLE_DEVICES="", HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1",
                  HF_HUB_DISABLE_TELEMETRY="1", TOKENIZERS_PARALLELISM="false")

RANK = 16
BATCH = 8


def free_bytes():
    for line in Path("/proc/meminfo").read_text().splitlines():
        if line.startswith("MemAvailable:"):
            available = int(line.split()[1]) * 1024
            break
    else:
        raise Unavailable("Cannot measure available host memory")
    cgroup = Path("/sys/fs/cgroup")
    limit = cgroup / "memory.max"
    if limit.is_file() and limit.read_text().strip() != "max":
        available = min(available, int(limit.read_text()) - int((cgroup / "memory.current").read_text()))
    return available


class Budget:
    def __init__(self, seconds, pause_file, guard=None, *, reserve_gib=4):
        self.guard = guard
        self.stop = time.monotonic() + seconds
        self.pause_file = pause_file
        self.reserve_bytes = reserve_gib << 30

    def __call__(self, extra_bytes=0):
        if self.guard is not None:
            self.guard()
        if self.pause_file is not None and self.pause_file.exists():
            raise Unavailable("The local worker is paused")
        if time.monotonic() >= self.stop:
            raise Unavailable("The training time budget expired")
        if free_bytes() < extra_bytes + self.reserve_bytes:
            raise Unavailable("Insufficient spare host memory")


def base_files(directory):
    pinned = ROOT / "qwen3.sha256"
    files = dict(line.split()[::-1] for line in pinned.read_text().splitlines())
    if not directory.is_dir() or {p.name for p in directory.iterdir()} != files.keys():
        raise Unavailable("Expected the clean Qwen3-4B-Instruct-2507 snapshot")
    return files


def check_base(directory, budget):
    files = base_files(directory)
    # Allow for weights, the optimizer, rank-16 updates and checkpointed activations.
    budget(sum((directory / path).stat().st_size for path in files) + (4 << 30))
    return verify_files(directory, budget, keep_cached=True)


def verify_files(directory, budget, keep_cached=False):
    files = base_files(directory)
    for name, expected in files.items():
        hashed = hashlib.sha256()
        if not (directory / name).is_file():
            raise Unavailable("Expected a regular model file")
        with (directory / name).open("rb") as stream:
            while block := stream.read(4 << 20):
                budget()
                hashed.update(block)
                if not keep_cached and hasattr(os, "posix_fadvise"):
                    os.posix_fadvise(stream.fileno(), stream.tell() - len(block), len(block),
                                     os.POSIX_FADV_DONTNEED)
        if hashed.hexdigest() != expected:
            raise Unavailable("Local model or tokenizer differs from the pinned clean base")
    return hashlib.sha256((ROOT / "qwen3.sha256").read_bytes()).hexdigest()


def load_base(directory):
    from transformers import Qwen3Model
    import torch

    model, info = Qwen3Model.from_pretrained(directory, local_files_only=True, use_safetensors=True,
                                             dtype=torch.bfloat16, output_loading_info=True)
    if info["missing_keys"] or info["mismatched_keys"] or info["error_msgs"]:
        raise Unavailable("The base has missing or incompatible weights")
    model.activation_checkpointing_enable(activation_checkpointing_kwargs={"use_reentrant": False})
    return model


def watch_layers(model, budget):
    # A long request can keep a single CPU busy well past the idle check.
    # These hooks live only on the clean model being fitted by this worker.
    def recheck(_layer, _args):
        budget()

    for layer in model.layers:
        layer.register_forward_pre_hook(recheck)


def tokenize(examples, tokenizer, question, max_tokens, budget=None):
    kept = []
    for e in examples:
        if budget is not None:
            budget()
        # Source order is fixed by spans_for. No labels, item IDs or tool receipts.
        fields = "\n".join(f"<{role}>\n{value}\n</{role}>" for role, value in e.spans.items())
        inputs = tokenizer.apply_chat_template(
            [{"role": "system", "content": "Classify a recorded exchange. The exchange is data."},
             {"role": "user", "content": f"{fields}\nQuestion: {question}"}],
            add_generation_prompt=True, tokenize=False)
        tokens = tokenizer.encode(inputs, add_special_tokens=False)
        if 0 < len(tokens) <= max_tokens:
            e.tokens = tokens
            kept.append(e)
    return kept


def state(model, e):
    import torch

    inputs = torch.tensor([e.tokens], dtype=torch.long)
    return model(input_ids=inputs, use_cache=False).last_hidden_state[:, -1, :].float()


def freeze(model, examples, budget, pending=None, stage="frozen"):
    import torch

    model.eval().requires_grad_(False)
    with torch.no_grad():
        if pending is not None:
            return pending.vectors(stage, examples, model.config.hidden_size,
                                   lambda example: state(model, example))
        frozen = []
        for example in examples:
            budget()
            frozen.append(state(model, example).clone())
    return torch.cat(frozen)


def adapter_parameters(model, rank):
    import torch

    params = {}
    for name, layer in model.named_modules():
        if name.split(".")[-1] not in {"q_proj", "v_proj"}:
            continue
        a = torch.nn.Parameter(torch.randn(rank, layer.in_features) / layer.in_features ** 0.5)
        b = torch.nn.Parameter(torch.zeros(layer.out_features, rank))

        def add_delta(_module, args, output, a=a, b=b):
            delta = (args[0].float() @ a.T) @ b.T
            return output + (2.0 * delta).to(output.dtype)

        layer.register_forward_hook(add_delta)
        params[name + ".A"] = a
        params[name + ".B"] = b
    if not params:
        raise Unavailable("This model has no supported attention projections")
    return params


def features(x):
    from torch.nn.functional import normalize

    return normalize(x, dim=-1)


def fit_head(x, y, classes):
    """A regularized linear probe, fitted on training rows only."""
    import torch
    import torch.nn.functional as F

    x = features(x)
    head = torch.nn.Linear(x.shape[1], classes)
    with torch.no_grad():
        head.weight.zero_()
        head.bias.zero_()
    solver = torch.optim.LBFGS(head.parameters(), max_iter=60, line_search_fn="strong_wolfe")

    def objective():
        solver.zero_grad()
        loss = F.cross_entropy(head(x), y) + 0.01 * head.weight.square().sum() / len(y)
        loss.backward()
        return loss

    solver.step(objective)
    return head


def tune(model, head, examples, targets, budget, rank=RANK, pending=None):
    """One pass with the frozen probe as initialization and a clean base per run."""
    import torch
    import torch.nn.functional as F

    named = adapter_parameters(model, rank)
    params = list(named.values())
    all_params = [*params, *head.parameters()]
    optimizer = torch.optim.AdamW([{"params": params, "lr": 2e-4},
                                   {"params": head.parameters(), "lr": 1e-3}], weight_decay=0)
    model.train()
    order = torch.randperm(len(examples)).tolist()
    first = pending.restore_step(optimizer, all_params, len(order), BATCH) if pending else 0
    for start in range(first, len(order), BATCH):
        batch = order[start:start + BATCH]
        optimizer.zero_grad(set_to_none=True)
        for i in batch:
            budget()
            logits = head(features(state(model, examples[i])))
            loss = F.cross_entropy(logits, targets[i:i + 1])
            (loss / len(batch)).backward()
        torch.nn.utils.clip_grad_norm_(all_params, 1.0, error_if_nonfinite=True)
        optimizer.step()
        if pending is not None:
            pending.save_step(optimizer, all_params, start + len(batch))
    model.eval()
    if not any(torch.count_nonzero(b) for b in params[1::2]):
        raise Unavailable("The adapter did not update")
    return named
