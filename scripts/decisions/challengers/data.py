"""Rebuild the *exact* numeric comparison saved by Mike. Keep records in memory."""
import hashlib
import json
import math
import subprocess
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

from .learners import MAX_COLUMNS, MAX_ROWS

ROOT = Path(__file__).resolve().parent
PARTS = ("train", "cal", "test")
KEYS = ("family", "group_key", "item_key")


class Unsupported(Exception):
    """Safe to describe in the local aggregate report."""


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",", ":"),
                                     allow_nan=False).encode()).hexdigest()


def fetch(script, *parameters):
    pg = "-c statement_timeout=5000 -c lock_timeout=2000 -c default_transaction_read_only=on"
    result = subprocess.run([
        "docker", "exec", "-i", "-e", "PGOPTIONS=" + pg, "armitage-pg",
        "psql", "-XqAtw", "-U", "mike_adhoc", "-d", "claude_proxy",
        "-v", "ON_ERROR_STOP=1", *parameters,
    ], input=(ROOT / script).read_bytes(), capture_output=True, timeout=20)
    if result.returncode:
        raise Unsupported("Evidence read failed or exceeded its time budget")
    return [json.loads(line) for line in result.stdout.splitlines()]


def instant(text):
    value = datetime.fromisoformat(text)
    if value.utcoffset() is None:
        raise Unsupported("Ambiguous evidence time")
    return value


def identities(rows):
    return {("item" if key == "item_key" else "family", r[key]) for key in KEYS for r in rows}


@dataclass
class Cohort:
    meta: dict
    parts: dict
    fingerprint: str

    @property
    def scope(self):
        return "/".join(self.meta[k] for k in ("point", "variant", "axis"))

    @property
    def evaluation(self):
        return self.parts["cal"] + self.parts["test"]

    def related(self, other):
        if (any(self.meta[k] != other.meta[k] for k in ("point", "variant"))
                or self.meta["axis"] == other.meta["axis"]):
            return []
        held = identities(self.evaluation)
        cutoff = instant(self.meta["windows"]["calibration_from"])
        return [r for r in other.parts["train"] if instant(r["known_at"]) < cutoff
                and identities([r]).isdisjoint(held)]


def validate(meta, rows):
    if meta.get("error") or len(rows) != sum(meta[p] for p in PARTS):
        raise Unsupported("Evidence missing, changed or withdrawn")
    if len(rows) > MAX_ROWS * 2 or len(meta["model"]["inputs"]) > MAX_COLUMNS:
        raise Unsupported("Manifest exceeds the comparison budget")
    windows = meta["windows"]
    start, cal, test, end = (instant(windows[k]) for k in ("from", "calibration_from", "test_from", "to"))
    finish = instant(meta["finished_at"])
    if not start < cal < test <= end <= finish:
        raise Unsupported("Invalid evidence window")
    seen, parts = set(), {}
    if len({r["id"] for r in rows}) != len(rows) or len({r["item_key"] for r in rows}) != len(rows):
        raise Unsupported("Repeated case in the manifest")
    for part, first, boundary in zip(PARTS, (start, cal, test), (cal, test, finish)):
        subset = [r for r in rows if r["part"] == part]
        if not subset or len(subset) != meta[part]:
            raise Unsupported("Incomplete partition")
        for r in subset:
            if (not all(r[k] for k in KEYS) or r["target"] not in ("true", "false")
                    or type(r["approved"]) is not bool
                    or (part != "train" and r["source"] == "session_observation_v1")):
                raise Unsupported("Invalid evidence in partition")
            when, known = instant(r["decided_at"]), instant(r["known_at"])
            if (not first <= when <= known <= boundary or when > end
                    or (part != "test" and when >= boundary)):
                raise Unsupported("Late or misplaced outcome")
        keys = identities(subset)
        if not keys.isdisjoint(seen):
            raise Unsupported("Related work crosses partitions")
        seen.update(keys)
        parts[part] = subset
    if len(parts["train"]) > MAX_ROWS or len(parts["cal"]) + len(parts["test"]) > MAX_ROWS:
        raise Unsupported("Too many rows for a single comparison")
    return Cohort(meta, parts, digest([meta, rows]))


def read(run):
    result = fetch("cohort.sql", "-v", f"run_id={int(run)}")
    if not result or result[0].get("run_id") != run:
        raise Unsupported("No supported full numeric baseline for this run")
    return validate(result[0], result[1:])


def matrix(rows, model, *, auxiliary=False):
    import numpy as np

    columns = model["inputs"]
    values = np.zeros((len(rows), len(columns)), dtype=np.float64)
    available = set().union(*(r["features"].keys() for r in rows)) if auxiliary else None
    if auxiliary and not any(c["name"] in available for c in columns):
        raise Unsupported("Related task has no shared inputs")
    for j, col in enumerate(columns):
        name = col["name"]
        # Axis-specific columns absent from an entire auxiliary task must
        # produce no gradient in that task. Mask *after* scaling. An input
        # missing on only some rows still has to pass the original rules.
        if auxiliary and name not in available:
            continue
        if (col["spread"] <= 0 or col["low"] > col["high"]
                or not all(math.isfinite(col[k]) for k in ("spread", "low", "high"))):
            raise Unsupported("Invalid saved scaling")
        for i, row in enumerate(rows):
            features = row["features"]
            if col["always"] and name not in features:
                raise Unsupported("A required feature is absent")
            value = features.get(name, 0.0)
            if type(value) not in (float, int) or not math.isfinite(value):
                raise Unsupported("Invalid feature")
            values[i, j] = value
        np.clip(values[:, j], col["low"], col["high"], out=values[:, j])
        values[:, j] /= col["spread"]
    return values


def labels(rows):
    import numpy as np

    return np.array([int(r["target"] == "true") for r in rows])


def task(rows, model, *, auxiliary=False):
    return matrix(rows, model, auxiliary=auxiliary), labels(rows), [r["family"] for r in rows]
