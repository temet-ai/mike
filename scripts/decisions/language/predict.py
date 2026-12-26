#!/usr/bin/env python3
"""Score one later case with a verified local artifact. Never applies a decision."""
import argparse
import fcntl
import json
import os
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

import admission
import artifacts
import cohort
import reader
from cohort import Unavailable


def example(doc, item, kind):
    if any(item[field] != doc[field] for field in ("point", "variant", "axis")):
        raise Unavailable("Point, question version or axis mismatch")
    at = cohort.timestamp(item["decided_at"])
    if (cohort.timestamp(item["available_at"]) > at or at > datetime.now(timezone.utc)
            or at < max(cohort.timestamp(doc["created_at"]), cohort.timestamp(doc["finished_at"]))):
        raise Unavailable("The inputs or the fitted reader were unavailable at decision time")
    spans = cohort.spans_for(doc["variant"], item["spans"])
    if set(spans) != set(item["spans"]):
        raise Unavailable("Only the reviewed role spans are allowed")
    vector = None
    if kind == "stored":
        # Reconstructed training never authorizes a future vector at inference.
        vector, _ = cohort.vector_for(spans, item, doc["embedding_model"], False)
    return cohort.Example(0, "inference", "", "", None, spans, vector)


def logits(weights, row, model, kind, rank):
    import torch

    with torch.no_grad():
        if kind == "stored":
            x = torch.tensor([row.vector], dtype=torch.float32)
        else:
            if kind == "tuned":
                match = reader.adapter_parameters(model, rank)
                if match.keys() != weights.keys() - {"weight", "bias"}:
                    raise Unavailable("The adapter does not match the base")
                for key, param in match.items():
                    if param.shape != weights[key].shape:
                        raise Unavailable("Incompatible low-rank weights")
                    param.copy_(weights[key])
            x = reader.state(model.eval(), row)
        return torch.nn.functional.linear(reader.features(x), weights["weight"], weights["bias"])


def score(doc, kind, weights, row, model):
    import torch

    temperature = doc["scores"][kind]["temperature"]
    p = (logits(weights, row, model, kind, doc["rank"]).double() / temperature).softmax(1)[0]
    if not torch.isfinite(p).all():
        raise Unavailable("Invalid calibrated probabilities")
    classes = doc["classes"]
    return {"reader": kind, "answer": classes[p.argmax().item()],
            "probabilities": dict(zip(classes, p.tolist(), strict=True))}


def infer(args, item):
    started = time.monotonic()
    doc, _ = artifacts.open_manifest(args.digest)
    compare = getattr(args, "compare", False)
    selected = args.reader or doc["validation_winner"]
    kinds = ["frozen", "tuned"] if compare else [selected]
    if compare and "stored" in doc["weights"] and "vectors" in item:
        kinds.insert(0, "stored")
    row = example(doc, item, kinds[0])
    language = any(kind != "stored" for kind in kinds)
    guard = admission.Guard(doc, loading_model=language)
    budget = reader.Budget(args.seconds, args.pause_file, guard)
    budget.stop = started + args.seconds
    budget()
    artifacts.verify_evidence(doc)
    import torch

    torch.set_num_threads(1)
    torch.use_deterministic_algorithms(True)
    model = None
    if language:
        if args.base is None or reader.check_base(args.base, budget) != doc["base_digest"]:
            raise Unavailable("The original clean base is required")
        from transformers import AutoTokenizer

        tokenizer = AutoTokenizer.from_pretrained(args.base, local_files_only=True, trust_remote_code=False)
        if not reader.tokenize([row], tokenizer, doc["question"], doc["max_tokens"], budget):
            raise Unavailable("The role spans exceed this model's token budget")
        guard(force=True, before_loading=True)
        model = reader.load_base(args.base)
    # The adapter mutates the model's hooks. Always score the frozen reader first.
    scores = {}
    for kind in kinds:
        budget()
        _, _, weights = artifacts.open_model(args.digest, kind)
        scores[kind] = score(doc, kind, weights, row, model)
    artifacts.verify_evidence(doc)
    guard(force=True)
    budget()
    result = {"shadow_only": True, "artifact_digest": args.digest,
              "elapsed_ms": round(1000 * (time.monotonic() - started), 1)}
    if compare:
        result.update(readers=scores, validation_winner=selected,
                      unavailable=sorted(set(doc["weights"]) - set(scores)))
    else:
        result.update(scores[selected])
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("digest")
    parser.add_argument("--base", type=Path)
    pick = parser.add_mutually_exclusive_group()
    pick.add_argument("--reader", choices=sorted(artifacts.KINDS))
    pick.add_argument("--compare", action="store_true", help="Compare all available heads in one pass")
    parser.add_argument("--seconds", type=int, default=300)
    parser.add_argument("--pause-file", type=Path, default=Path.home() / ".pause-decider-fit")
    options = parser.parse_args()
    try:
        os.nice(10)
        request = json.load(sys.stdin)
        with (Path(__file__).parent / "replay.py").open("rb") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            print(json.dumps(infer(options, request), allow_nan=False))
    except Unavailable as exc:
        sys.exit(str(exc))
    except (OSError, subprocess.SubprocessError, ImportError, RuntimeError, ValueError, KeyError, TypeError) as exc:
        sys.exit(f"Local inference unavailable ({type(exc).__name__})")
