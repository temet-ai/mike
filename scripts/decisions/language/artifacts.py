"""Local, content-addressed bundles. They have no live routing or activation rights."""
import hashlib
import json
import os
import re
import tempfile
from datetime import UTC, datetime
from importlib.metadata import version
from pathlib import Path

import cohort
from cohort import ROOT, Unavailable
from questions import QUESTION, source_for

FORMAT = "mike-language-2"
KINDS = {"stored", "frozen", "tuned"}


def private_root(create=True):
    root = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state") / "mike/language"
    if create:
        root.mkdir(mode=0o700, parents=True, exist_ok=True)
    elif not root.exists() and not root.is_symlink():
        return root
    if root.is_symlink() or root.stat().st_uid != os.getuid() or root.stat().st_mode & 0o077:
        raise Unavailable("The local model directory must be private")
    return root


def code_digest():
    hashes = {f.name: hashlib.sha256(f.read_bytes()).hexdigest() for f in sorted(ROOT.iterdir())
              if f.suffix in {".py", ".sql", ".sha256"} and not f.name.startswith("test_")}
    return cohort.digest(hashes)


def store(run, report, readers, handoff):
    from safetensors.torch import save

    if "projection_digest" in report:
        raise Unavailable("A benchmark on part of a run cannot become a model")
    if not {"frozen", "tuned"} <= readers.keys() <= KINDS or report["validation_winner"] not in readers:
        raise Unavailable("Missing fitted language weights")
    fields = ("id", "point", "variant", "axis", "manifest_digest", "policy", "windows", "finished_at")
    metadata = {key: run[key] for key in fields}
    metadata.update({k: report[k] for k in (
        "code_digest", "evidence_digest", "tokenized_digest", "base_digest", "classes", "rank",
        "embedding_model", "vector_scope", "seed", "max_tokens", "torch", "transformers",
        "validation_winner", "scores", "comparisons", "comparison", "available_text", "matched",
    )})
    if "test_apart" in report:
        metadata["test_apart"] = report["test_apart"]
    metadata.update(format=FORMAT, shadow_only=True, question=QUESTION[run["axis"]],
                    handoff_digest=cohort.digest(handoff),
                    created_at=datetime.now(UTC).isoformat(), weights={})
    root = private_root() / "artifacts"
    root.mkdir(mode=0o700, exist_ok=True)
    if root.is_symlink() or root.stat().st_mode & 0o077:
        raise Unavailable("Model storage must be private")
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        for name, tensors in readers.items():
            data = save(tensors)
            metadata["weights"][name] = hashlib.sha256(data).hexdigest()
            (Path(tmp) / (name + ".safetensors")).write_bytes(data)
        key = cohort.digest(metadata)
        (Path(tmp) / "handoff.json").write_bytes(cohort.canonical(handoff))
        (Path(tmp) / "manifest.json").write_bytes(cohort.canonical(metadata))
        os.rename(tmp, root / key)
    return key


def open_manifest(key):
    if not re.fullmatch("[0-9a-f]{64}", key):
        raise Unavailable("Expected an artifact digest")
    directory = private_root(create=False) / "artifacts" / key
    if directory.is_symlink() or directory.stat().st_mode & 0o077 or directory.stat().st_uid != os.getuid():
        raise Unavailable("Model storage must be private")
    data = (directory / "manifest.json").read_bytes()
    doc = json.loads(data)
    if hashlib.sha256(data).hexdigest() != key or doc["format"] != FORMAT or doc["shadow_only"] is not True:
        raise Unavailable("Model manifest digest or format mismatch")
    if (doc["code_digest"] != code_digest() or doc["torch"] != version("torch")
            or doc["transformers"] != version("transformers")
            or not source_for(doc["point"], doc["variant"], doc["axis"])
            or doc["question"] != QUESTION[doc["axis"]]):
        raise Unavailable("The reader version or question changed")
    return doc, directory


def weights(doc, directory, name):
    if name not in KINDS or name not in doc["weights"]:
        raise Unavailable("No weights for this reader")
    data = (directory / (name + ".safetensors")).read_bytes()
    if hashlib.sha256(data).hexdigest() != doc["weights"][name]:
        raise Unavailable("Fitted weight digest mismatch")
    return data


def open_model(key, name=None):
    doc, directory = open_manifest(key)
    name = name or doc["validation_winner"]
    data = weights(doc, directory, name)
    from safetensors.torch import load

    return doc, name, load(data)


def verify_evidence(doc):
    run, rows = cohort.read_run(doc["id"])
    if (doc["manifest_digest"] != run["manifest_digest"]
            or doc["evidence_digest"] != cohort.digest([run, rows])):
        raise Unavailable("The evidence for this artifact has changed")
    return cohort.validate(run, rows)
