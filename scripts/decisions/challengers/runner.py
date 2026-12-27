"""Run bounded experiments alongside the language worker. Never change a route."""
import argparse
from functools import lru_cache
import fcntl
import json
import os
import subprocess
import tempfile
from datetime import datetime, timezone
from importlib.metadata import version
from pathlib import Path

from . import data, evaluate, learners


def directory():
    state = Path(os.getenv("XDG_STATE_HOME") or Path.home() / ".local/state")
    root = state / "mike" / "challengers"
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    if root.is_symlink() or root.stat().st_uid != os.getuid() or root.stat().st_mode & 0o077:
        raise data.Unsupported("The comparison directory must be private")
    return root


def history(root):
    for name in sorted(root.glob("*.json"), key=lambda p: p.stat().st_mtime, reverse=True):
        if not name.is_symlink():
            yield json.loads(name.read_text())


def record(root, result):
    path = root / (result["digest"] + ".json")
    with tempfile.NamedTemporaryFile(dir=root, mode="w", delete=False) as output:
        try:
            json.dump(result, output, sort_keys=True, allow_nan=False)
            output.flush()
            os.fsync(output.fileno())
            os.replace(output.name, path)
        finally:
            Path(output.name).unlink(missing_ok=True)


def software():
    return data.digest({
        "packages": {k: version(k) for k in ("numpy", "torch", "scikit-learn")},
        "code": {f.name: f.read_text() for f in sorted(data.ROOT.iterdir())
                 if f.suffix in {".sql", ".py"}},
    })


def scope(row):
    return "/".join(row[k] for k in ("point", "variant", "axis"))


def related(primary, jobs):
    for job in jobs:
        if (job["point"] == primary.meta["point"] and job["variant"] == primary.meta["variant"]
                and job["axis"] != primary.meta["axis"]):
            yield job["run_id"]


def run(root, job, jobs, build):
    main = data.read(job["run_id"])
    others, skipped = [], []
    for run_id in list(related(main, jobs))[:learners.MAX_AUXILIARY]:
        try:
            others.append(data.read(run_id))
        except data.Unsupported:
            skipped.append(run_id)
    sources = [main] + others
    key = data.digest([build, [c.fingerprint for c in sources], skipped])
    summary = {"scope": main.scope, "run_id": job["run_id"], "digest": key}
    if (root / (key + ".json")).is_file():
        return {**summary, "state": "cached"}
    result = evaluate.compare(main, others)
    for source in sources:
        if data.read(source.meta["run_id"]).fingerprint != source.fingerprint:
            raise data.Unsupported("Evidence changed during the fit")
    result.update(summary, source_runs=[c.meta["run_id"] for c in sources], software=build, state="compared", skipped_auxiliary=skipped,
                  learner_version=main.meta["learner_version"],
                  manifest_digest=main.meta["manifest_digest"], model_digest=main.meta["model_digest"],
                  windows=main.meta["windows"], finished_at=datetime.now(timezone.utc).isoformat())
    record(root, result)
    return result


def sweep(root, args):
    jobs = data.fetch("pick.sql")
    if args.run_id:
        selected = [{"run_id": run} for run in dict.fromkeys(args.run_id)]
    else:
        last = {}
        for entry in history(root):
            last.setdefault(entry["scope"], entry["finished_at"])
        selected = sorted(jobs, key=lambda item: last.get(scope(item), ""))
    build = software()
    for job in selected:
        try:
            result = run(root, job, jobs, build)
        except data.Unsupported as exc:
            result = {"run_id": job["run_id"], "state": "unavailable", "reason": str(exc)}
        except (OSError, subprocess.SubprocessError, ValueError, TypeError, KeyError,
                ImportError, RuntimeError, ArithmeticError) as exc:
            result = {"run_id": job["run_id"], "state": "error", "reason": type(exc).__name__}
        yield result
        if args.one and result["state"] == "compared":
            break


def current_history(root, requested):
    build = software()
    checked = lru_cache(maxsize=40)(lambda run: data.read(run).fingerprint)
    seen = set()
    for record in history(root):
        rid = record["run_id"]
        if rid in seen or (requested and rid not in requested) or record["software"] != build:
            continue
        seen.add(rid)
        try:
            evidence = [checked(i) for i in record["source_runs"]]
            if data.digest([build, evidence, record["skipped_auxiliary"]]) != record["digest"]:
                raise data.Unsupported("The recorded evidence has changed")
            yield record
        except data.Unsupported as exc:
            yield {"run_id": rid, "state": "unavailable", "reason": str(exc)}
        if not requested and len(seen) >= 8:
            break


def compact(entry):
    if entry.get("state") != "compared":
        return entry
    out = {k: entry[k] for k in ("run_id", "scope", "state", "finished_at",
                                 "calibration_choice", "fit_and_predict_seconds")}
    for population in ("all", "approved"):
        sample = entry["test"][population]
        out[population] = {"cases": sample["cases"], "families": sample["families"],
                           "right": {m: s["right"] for m, s in sample.get("methods", {}).items()}}
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id", type=int, nargs="*", help="Saved numeric run IDs. Defaults to latest per question")
    parser.add_argument("--history", action="store_true", help="Read prior aggregate reports without fitting")
    parser.add_argument("--full", action="store_true", help="Show errors, families, losses and intervals by source")
    parser.add_argument("--one", action="store_true", help="Stop after one new successful comparison")
    args = parser.parse_args()
    os.umask(0o077)
    try:
        root = directory()
        if args.history:
            results = list(current_history(root, args.run_id))
        else:
            with (root / "fit.lock").open("a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                results = list(sweep(root, args))
        print(json.dumps(results if args.full else list(map(compact, results)), allow_nan=False))
        return int(any(r["state"] in ("unavailable", "error") for r in results) and not args.one)
    except BlockingIOError:
        parser.exit(1, "Another numeric comparison is running\n")
    except data.Unsupported as exc:
        parser.exit(1, str(exc) + "\n")
