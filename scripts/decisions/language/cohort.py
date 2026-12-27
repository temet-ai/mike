"""Read a trainer manifest without writing prompts, embeddings or labels to disk."""
import hashlib
import json
import math
import re
import subprocess
from collections import Counter
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

from questions import (CORRECTION, OBSERVATION, REPLY, SCORED_APART, SELECTION, STOP, TRAINS_ONLY, VERDICT,
                       accepts, source_for)

ROOT = Path(__file__).resolve().parent
PARTS = ("train", "calibration", "test")
SECRET = re.compile(
    r"(?i)-----BEGIN .*?PRIVATE KEY-----|(?:bearer|basic)\s+\S{12,}|"
    r"(?:token|password|api[_-]?key|secret)\s*[:=]\s*\S{5,}|"
    r"\b(?:sk-|gh[pousr]_|github_pat_|AKIA|xox[baprs]-)[\w-]{12,}"
)


class Unavailable(Exception):
    """A comparison that cannot be supported by the current evidence."""


class Refused(Unavailable):
    """Evidence the run was made from no longer counts. Found by a read, before any fit."""


class Partial(Unavailable):
    """Every example still counts, but the text of some cannot be verified."""


def query(sql, **parameters):
    settings = "-c statement_timeout=5000 -c lock_timeout=2000 -c default_transaction_read_only=on"
    result = subprocess.run([
        "docker", "exec", "-i", "-e", "PGOPTIONS=" + settings, "armitage-pg",
        "psql", "-U", "mike_adhoc", "-d", "claude_proxy", "-XqAt",
        "-v", "ON_ERROR_STOP=1",
        *(arg for k, v in parameters.items() for arg in ("-v", f"{k}={v}")),
    ], input=sql.encode(), capture_output=True, timeout=20, check=False)
    if result.returncode:
        if b'decisions.learning_runs" does not exist' in result.stderr:
            raise Unavailable("Mike has no learning_runs table yet")
        raise Unavailable("Could not read this manifest. Check migrations, database access and query time.")
    return [json.loads(line) for line in result.stdout.splitlines()]


def read_run(run_id, *, settings=False):
    sql = (ROOT / "manifest.sql").read_text()
    if settings:
        if not sql.rstrip().endswith("COMMIT;"):
            raise Unavailable("Expected the full manifest transaction")
        sql = sql.rstrip().removesuffix("COMMIT;") + (ROOT / "handoff_settings.sql").read_text() + "\nCOMMIT;"
    lines = query(sql, run_id=int(run_id))
    if not lines:
        raise Unavailable("No learning run with that ID")
    if settings:
        if len(lines) < 2:
            raise Unavailable("Missing replay settings")
        return lines[0], lines[1:-1], lines[-1]
    return lines[0], lines[1:]


def timestamp(value):
    instant = datetime.fromisoformat(value)
    if instant.utcoffset() is None:
        raise Unavailable("A time has no offset")
    return instant


def refusal(run):
    found = [f"{r['reason']} in {r['source']} ({r['examples']})" for r in run.get("refused") or []]
    return "Evidence no longer counts: " + (", ".join(found) or "unknown reason") + ". Use the next refit."


def validate(run, rows, *, omitted_ids=frozenset()):
    expected = [(i, part) for part in PARTS for i in run[part + "_ids"]]
    lookup = {r["id"]: r for r in rows}
    if len(lookup) != len(rows) or len(dict(expected)) != len(expected):
        raise Unavailable("Duplicate examples in trainer manifest")
    left_out = [row["id"] for row in run.get("left_out") or []]
    if not lookup.keys().isdisjoint(left_out):
        raise Unavailable("An example is both verified and left out")
    if set(lookup) != set(dict(expected)):
        if sorted([*lookup, *left_out]) == sorted(dict(expected)):
            raise Partial("Some text cannot be verified, so the full comparison is unavailable")
        raise Refused(refusal(run))
    expected_source = source_for(run["point"], run["variant"], run["axis"])
    if expected_source is None:
        raise Unavailable("No reviewed text projection for this variant")
    if not expected:
        raise Unavailable("No eligible examples in the run")
    window = {key: timestamp(run["windows"][key]) for key in ("from", "calibration_from", "test_from", "to")}
    groups, items = {}, set()
    for i, part in expected:
        row = lookup[i]
        if (row["role"] != "fit" or row["version"] != 1
                or not accepts(row["source"], row["writer"], expected_source)):
            raise Unavailable("Ineligible evidence")
        if row["source"] == OBSERVATION[0] and part != "train":
            raise Unavailable("A session's observation can only train")
        if row.get("proof_valid") is not True or (i not in omitted_ids and row.get("target") in (None, "", "unsure")):
            raise Refused("The independent proof is absent, stale or disputed")
        if row.get("chance") is not None and not 0 < row["chance"] <= 1:
            raise Unavailable("Invalid exposure probability")
        if row["item_key"] in items:
            raise Unavailable("Multiple labels for one item and axis")
        items.add(row["item_key"])
        if not row["group_key"] or (row["family"] and row["group_key"] != row["family"]):
            raise Unavailable("This turn does not use its session family as its group")
        for key in (row["group_key"], row["family"]):
            if key and groups.setdefault(key, part) != part:
                raise Unavailable("A group crosses partition boundaries")
        decision = timestamp(row["decided_at"])
        known = timestamp(row["known_at"])
        cutoff = [window["calibration_from"], window["test_from"], timestamp(run["finished_at"])]
        actual_part = int(decision >= window["calibration_from"]) + int(decision >= window["test_from"])
        if not window["from"] <= decision <= window["to"] or PARTS[actual_part] != part:
            raise Unavailable("A decision is outside its trainer window")
        if known > cutoff[actual_part]:
            raise Unavailable("A label was unknown at the partition cutoff")
    return [(lookup[i], part) for i, part in expected]


PREVIOUS = ("earlier_request", "answer_before_the_request")
EXTRA_DIALOGUE = (*PREVIOUS, "assistant_last_message")
# Old captures share a question version with whole exchanges. At exactly the
# former cap the snapshot cannot prove that it contains the whole text.
EXCHANGE_CAPS = {"earlier_request": 400, "answer_before_the_request": 600,
                 "operator_request": 1000, "program_request": 1000, "assistant_turn_end": 3000,
                 "assistant_last_message": 1500, "operator_next_message": 2000, "program_next_message": 2000}
VERDICT_CAPS = {"prompt": 1500, "lesson": 1200, "assistant_turn_end": 2500}


def dialogue(variant, source):
    if variant not in STOP | REPLY | CORRECTION:
        raise Unavailable("unsupported exchange")
    roles = [(key,) for key in PREVIOUS if key in source]
    roles.append(("operator_request", "program_request"))
    roles.append(("assistant_turn_end",))
    if variant in STOP:
        if any(key.endswith("_next_message") or key == "assistant_last_message" for key in source):
            raise Unavailable("A stop example contains a later message")
        if ("program" in variant) != ("program_request" in source):
            raise Unavailable("wrong request author")
    else:
        if "assistant_last_message" in source:
            roles.append(("assistant_last_message",))
        roles.append(("operator_next_message", "program_next_message"))
        if ("program" in variant) != ("program_next_message" in source):
            raise Unavailable("wrong next author")
        if variant == "correction_classifier_interjection_v3":
            roles.append(("stage",))
    return roles


def spans_for(variant, source):
    if not isinstance(source, dict):
        raise Unavailable("missing exchange")
    if variant in SELECTION | VERDICT:
        roles = [("prompt",), ("lesson",)]
        caps = {}
        if variant in VERDICT:
            roles.append(("assistant_turn_end",))
            caps = VERDICT_CAPS
    else:
        roles = dialogue(variant, source)
        caps = EXCHANGE_CAPS
    fields = {}
    for choices in roles:
        keys = [key for key in choices if key in source]
        if len(keys) != 1:
            raise Unavailable("missing or ambiguous role")
        value = source[keys[0]]
        if not isinstance(value, str) or not value.strip():
            raise Unavailable("missing text")
        if len(value) == caps.get(keys[0]):
            raise Unavailable("possibly clipped at the previous text limit")
        if SECRET.search(value):
            raise Unavailable("possible secret")
        fields[keys[0]] = value
    return fields


def same_text(text, chunks):
    # Mike trims whitespace at chunk boundaries only.
    if not chunks:
        return False
    for index, chunk in enumerate(chunks):
        if index:
            text = text.lstrip()
        if not chunk or not text.startswith(chunk):
            return False
        text = text[len(chunk):]
    return not text


def vector_for(fields, row, model, reconstruct):
    values, late = [], False
    by_role = row["vectors"] or {}
    for name, text in fields.items():
        # Stored turn vectors cover the request, its closing reply and the
        # next message. Additional context is available to the text readers.
        if name in EXTRA_DIALOGUE:
            continue
        role = name
        if name not in {"prompt", "lesson", "stage"}:
            role = "prompt" if name.endswith("_request") else "assistant" if name == "assistant_turn_end" else "reply"
        if role not in by_role:
            raise Unavailable("missing vector")
        item = by_role[role]
        if item["model"] != model:
            raise Unavailable("different vector space")
        if not same_text(text, item["texts"]):
            raise Unavailable("text differs from chunks")
        if timestamp(item["embedded_at"]) > timestamp(row["decided_at"]):
            if not reconstruct:
                raise Unavailable("late vector")
            late = True
        vector = json.loads(item["mean"])
        if len(vector) != 768 or not all(math.isfinite(v) for v in vector):
            raise Unavailable("invalid vector")
        length = math.hypot(*vector)
        if not length:
            raise Unavailable("zero vector")
        values.extend(v / length for v in vector)
    return values, late


@dataclass
class Example:
    id: int
    part: str
    group: str
    target: str
    incumbent: str | None
    spans: dict
    vector: list | None
    tokens: list | None = None
    chance: float = 1.0
    replays: dict | None = None
    source: str | None = None


def scored_apart(example):
    """A test example whose kind of label must not be pooled with the others."""
    return example.part == "test" and example.source in SCORED_APART


def prepare(run, rows, model, reconstruct, check=validate):
    examples, missing, vector_missing = [], Counter(), Counter()
    by_part = {part: Counter() for part in PARTS}
    late = 0
    for row, part in check(run, rows):
        if row["source"] == "blind_check_hard" and part != "train":
            missing["targeted check outside training"] += 1
            by_part[part]["targeted check outside training"] += 1
            continue
        if row["source"] in TRAINS_ONLY and part != "train":
            missing["training-only label outside training"] += 1
            by_part[part]["training-only label outside training"] += 1
            continue
        try:
            fields = spans_for(run["variant"], row["spans"])
        except Unavailable as problem:
            missing[str(problem)] += 1
            by_part[part][str(problem)] += 1
            continue
        try:
            vector, after = vector_for(fields, row, model, reconstruct)
            late += int(after)
        except Unavailable as problem:
            vector_missing[str(problem)] += 1
            vector = None
        examples.append(Example(row["id"], part, row["family"] or row["group_key"],
                                row["target"], row["incumbent"], fields, vector,
                                chance=row.get("chance") or 1.0, replays=row.get("replays"),
                                source=row["source"]))
    return examples, {"unusable_text": missing, "unusable_text_by_part": by_part,
                      "unusable_vectors": vector_missing,
                      "later_vectors_reconstructed": late}


def canonical(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False,
                      allow_nan=False, separators=(",", ":")).encode()


def digest(value):
    return hashlib.sha256(canonical(value)).hexdigest()


def support(examples):
    report = {}
    for part in PARTS:
        rows = [e for e in examples if e.part == part and not scored_apart(e)]
        families = {}
        for row in rows:
            families.setdefault(row.target, set()).add(row.group)
        report[part] = {"groups": len({e.group for e in rows}), "rows": len(rows),
                        "groups_by_answer": {k: len(v) for k, v in families.items()},
                        "classes": Counter(e.target for e in rows),
                        "sources": Counter(e.source for e in rows)}
    apart = {}
    for row in filter(scored_apart, examples):
        apart.setdefault(row.source, []).append(row)
    if apart:
        report["test_apart"] = {source: {"groups": len({e.group for e in rows}), "rows": len(rows),
                                         "classes": Counter(e.target for e in rows)}
                                for source, rows in sorted(apart.items())}
    return report


def requirements(examples, policy):
    parts = support(examples)
    enough = policy["min_class_examples"]
    classes = parts["train"]["classes"]
    if len(classes) < 2 or min(classes.values()) < enough:
        yield f"Training needs at least two classes and {enough} examples per class"
    for answer, groups in parts["train"]["groups_by_answer"].items():
        if groups < 2:
            yield f"Training needs a second independent group for {answer}"
    if parts["calibration"]["groups"] < 2:
        yield "Calibration needs two independent groups"
    if parts["calibration"]["rows"] < enough or len(parts["calibration"]["classes"]) < 2:
        yield f"Calibration needs {enough} rows and at least two classes"
    if parts["test"]["groups"] < policy["min_test_groups"]:
        yield f"Test needs {policy['min_test_groups']} independent groups"
    apart = parts.get("test_apart", {})
    for part, held in (("calibration", [parts["calibration"]]), ("test", [parts["test"], *apart.values()])):
        if any(support["classes"].keys() - classes.keys() for support in held):
            yield f"{part} includes an answer absent from training"
