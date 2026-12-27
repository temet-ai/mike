#!/usr/bin/env python3
"""Readiness and opt-in replay of the latest supported Mike training runs."""
import argparse
import fcntl
import json
import os
import socket
import sqlite3
import subprocess
import sys
import time
from argparse import Namespace
from importlib.util import find_spec
from pathlib import Path

import admission
import artifacts
import cohort
import replay
import resume
import schedule
import side_studies
import verified
from cohort import ROOT, Unavailable
from reader import base_files


# Outcomes of an attempt that ended at the evidence, before a model was loaded.
CHEAP = {"partial", "refused"}


class History:
    def __init__(self, path, read_only=False):
        if read_only:
            if path.is_file():
                self.db = sqlite3.connect(path.absolute().as_uri() + "?mode=ro", uri=True)
                return
            path = ":memory:"
        self.db = sqlite3.connect(path)
        self.db.execute("""
            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY, seen_at TEXT DEFAULT CURRENT_TIMESTAMP,
                scope TEXT NOT NULL, run_id INTEGER NOT NULL, digest TEXT NOT NULL,
                state TEXT NOT NULL, report TEXT NOT NULL
            )
        """)
        self.db.execute("CREATE INDEX IF NOT EXISTS by_scope ON history (scope, state, id)")

    def recover(self):
        # Only the current writer, after taking the lock, may mark an earlier
        # process interrupted. An interrupted attempt never counts as a fit.
        with self.db:
            self.db.execute("""
                UPDATE history SET state = 'interrupted'
                WHERE state = 'running'
                  AND id IN (SELECT max(id) FROM history GROUP BY scope)
            """)

    def list(self):
        rows = self.db.execute("""SELECT seen_at, scope, run_id, digest, state, report
                                  FROM history ORDER BY id DESC LIMIT 50""")
        return [{"time": t, "scope": s, "run": i, "digest": d, "state": status,
                 "report": verified.public(json.loads(report))} for t, s, i, d, status, report in rows]

    def last_attempt(self):
        return self.db.execute("""
            SELECT coalesce(max(seen_at), '') FROM history WHERE state IN ('running', 'interrupted', 'retry')
        """).fetchone()[0]

    def completed(self):
        rows = self.db.execute("""
            SELECT scope, run_id, report FROM history
            WHERE id IN (SELECT max(id) FROM history WHERE state = 'compared' GROUP BY scope)
        """)
        return {scope: (run_id, json.loads(report)) for scope, run_id, report in rows}

    def cached(self, job):
        return self.db.execute("""
            SELECT state FROM history WHERE scope = ? AND digest = ?
                AND state IN ('compared', 'insufficient', 'partial')
            ORDER BY id DESC LIMIT 1""", (scope(job), job["manifest_digest"])).fetchone()

    def record(self, job, state, report):
        digest = job["manifest_digest"]
        data = json.dumps(report, sort_keys=True, allow_nan=False)
        row = self.db.execute("""SELECT digest, state, report FROM history
            WHERE scope = ? ORDER BY id DESC LIMIT 1""", (scope(job),)).fetchone()
        if row != (digest, state, data):
            with self.db:
                self.db.execute("""
                    INSERT INTO history(scope, run_id, digest, state, report)
                    VALUES (?,?,?,?,?)
                """, (scope(job), job["id"], digest, state, data))


def scope(job):
    return "/".join(job[k] for k in ("point", "variant", "axis"))


def pending(history):
    prior = history.completed()
    ids = "{" + ",".join(str(old[0]) for old in prior.values()) + "}"
    rows = cohort.query((ROOT / "pending.sql").read_text(), completed=ids)
    seen = dict(history.db.execute("SELECT scope, max(id) FROM history GROUP BY scope"))
    for job in sorted(rows, key=lambda row: seen.get(scope(row), 0)):
        if not cohort.source_for(job["point"], job["variant"], job["axis"]):
            continue
        previous = prior.get(scope(job), (None, None))[1]
        yield job, previous


def assess(args, job, history, previous):
    summary = {key: job[key] for key in ("id", "manifest_digest", "fresh", "train", "calibration", "test")}
    summary["scope"] = scope(job)
    summary["prior_invalid"] = job.get("prior_invalid", False)
    cached = history.cached(job)
    if cached:
        if summary["prior_invalid"] and cached[0] == "compared":
            return {**summary, "state": "invalidated", "reason": "Awaiting a refit on corrected evidence"}
        return {**summary, "state": "cached", "outcome": cached[0]}
    reason = admission.fit_reason(job, previous)
    if reason:
        return {**summary, "state": "insufficient", "reason": reason}
    if not args.run_on:
        return {**summary, "state": "eligible_by_counts"}
    return {**summary, "state": "queued"}


def attempt(args, job, history, previous=None, partial=False):
    options = Namespace(**vars(args), run_id=job["id"], verified_only=partial,
                        previous=None if job.get("prior_invalid") else previous)
    result = "projection_digest" if partial else "artifact_digest"
    guard = admission.Guard(job)
    report = {}
    try:
        if args.pause_file is not None and args.pause_file.exists():
            raise Unavailable("The local worker is paused")
        guard()
        history.record(job, "running", {})
        replay.replay(options, report, guard)
        if (report.get("status") != "compared" or not report.get(result)
                or report.get("manifest_digest") != job["manifest_digest"]):
            raise Unavailable("The comparison did not produce a result for the queued manifest")
        return "compared", report
    except cohort.Partial as exc:
        return "partial", {**report, "reason": str(exc)}
    except cohort.Refused as exc:
        return "refused", {**report, "reason": str(exc)}
    except replay.Insufficient as exc:
        return "insufficient", {**report, "reason": str(exc)}
    except Unavailable as exc:
        return "retry", {**report, "reason": str(exc)}
    except (OSError, subprocess.SubprocessError, ImportError, RuntimeError,
            ValueError, TypeError, KeyError, ArithmeticError) as exc:
        return "retry", {"reason": "Local replay failed (" + type(exc).__name__ + ")"}


def cycle(args, history, benchmark=None):
    # Offer the slot to the less recently attempted queue first. A permanently
    # failing direct replay cannot keep every verified comparison waiting.
    first = benchmark is not None and benchmark.last_attempt() < history.last_attempt()
    early = list(verified_cycle(args, history, benchmark, False)) if first else []
    done = any("report" in result for result in early)
    queue = []
    for job, previous in pending(history):
        result = assess(args, job, history, previous)
        if result["state"] == "queued" and not done:
            state, report = attempt(args, job, history)
            history.record(job, state, report)
            result.update(state=state, report=verified.public(report))
            # Finding unverified text or lost evidence costs one read, so the sweep can go on.
            done = state not in CHEAP
        elif args.run_on and result["state"] in {"insufficient", "invalidated"}:
            history.record(job, result["state"], result)
        queue.append(result)
    if benchmark is not None and not first:
        early = list(verified_cycle(args, history, benchmark, done))
    return queue + early


def verified_cycle(args, direct, history, done):
    """Benchmark a manifest on its verified text once the direct comparison has refused it."""
    for job, previous in pending(history):
        if not verified.applies(job) or direct.cached(job) != ("partial",):
            continue
        if args.run_on and previous is not None and not job.get("prior_invalid"):
            try:
                verified.recheck(previous)
            except verified.Changed:
                job = dict(job, prior_invalid=True)
            except (Unavailable, OSError, subprocess.SubprocessError):
                yield {"id": job["id"], "scope": scope(job), "projection": verified.PROJECTION,
                       "state": "retry", "reason": "Cannot verify the previous comparison yet"}
                continue
        # The SQL count includes excluded groups, so check growth on the
        # retained examples in replay before loading the model.
        result = dict(assess(args, job, history, None), projection=verified.PROJECTION)
        if result["state"] == "queued" and not done:
            state, report = attempt(args, job, history, previous, partial=True)
            history.record(job, state, report)
            result.update(state=state, report=verified.public(report))
            done = state not in CHEAP
        elif args.run_on and result["state"] in {"insufficient", "invalidated"}:
            history.record(job, result["state"], result)
        yield result


def main(args):
    if args.run_on and args.run_on != socket.gethostname():
        raise Unavailable("The selected worker is a different host")
    if args.run_on:
        schedule.runtime()
    os.umask(0o077)
    root = artifacts.private_root(create=bool(args.run_on))
    recipe = [artifacts.code_digest(), args.embedding_model, args.max_tokens, args.reconstruct_vectors]
    path = root / f"history-{cohort.digest(recipe)}.sqlite3"
    # The benchmark on verified text has a history of its own. Neither is a prior of the other.
    benchmark_path = root / f"verified-{cohort.digest([verified.PROJECTION, *recipe])}.sqlite3"
    if not args.run_on:
        history = History(path, read_only=True)
        benchmark = History(benchmark_path, read_only=True)
    if args.history:
        rows = [dict(row, projection=verified.PROJECTION) for row in benchmark.list()]
        print(json.dumps(history.list() + rows, indent=2))
        return
    if not args.run_on:
        missing = [name for name in ("torch", "transformers", "safetensors") if find_spec(name) is None]
        checks = {"missing_packages": missing, "base": "supply --base to check local files"}
        if args.base:
            try:
                base_files(args.base)
                checks["base"] = "files present, weights verified before fitting"
            except Unavailable as exc:
                checks["base"] = str(exc)
        for name, check in (("capacity", lambda: admission.capacity(True)), ("services", admission.check_services),
                            ("idle", admission.check_idle)):
            try:
                check()
                checks[name] = "ok"
            except Unavailable as exc:
                checks[name] = str(exc)
        try:
            checks["latest"] = cycle(args, history, benchmark)
        except Unavailable as exc:
            checks["latest"] = str(exc)
        print(json.dumps(checks, indent=2))
        return
    os.nice(10)
    # One writer per local state directory, and no simultaneous manual replay.
    with (root / "worker.lock").open("a") as lock, Path(replay.__file__).open("rb") as manual:
        for file in (lock, manual):
            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        history, benchmark = History(path), History(benchmark_path)
        history.recover()
        benchmark.recover()
        while True:
            resume.prune()
            print(json.dumps({"offline": side_studies.sweep(args, root)}), flush=True)
            try:
                result = cycle(args, history, benchmark)
            except (Unavailable, OSError, subprocess.SubprocessError) as exc:
                result = {"state": "retry", "reason": str(exc) if isinstance(exc, Unavailable) else type(exc).__name__}
            print(json.dumps(result, allow_nan=False), flush=True)
            if args.interval == 0:
                break
            time.sleep(args.interval)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--run-on", help="Only fit on this exact hostname")
    mode.add_argument("--history", action="store_true", help="Latest local transitions and reports")
    parser.add_argument("--base", type=Path, help="Pinned clean local model directory")
    parser.add_argument("--interval", type=int, default=0, help="Seconds between sweeps, zero for one sweep")
    parser.add_argument("--pause-file", type=Path)
    parser.add_argument("--seconds", type=int, default=14400)
    parser.add_argument("--max-tokens", type=int, default=3500)
    parser.add_argument("--embedding-model", default="embeddinggemma")
    parser.add_argument("--reconstruct-vectors", action="store_true")
    args = parser.parse_args()
    if args.run_on and not args.base:
        parser.error("--run-on requires --base")
    if args.interval != 0 and (args.interval < 60 or not args.run_on):
        parser.error("--interval requires --run-on and at least 60 seconds")
    if args.seconds <= 0 or not 1 <= args.max_tokens <= 3500:
        parser.error("Use a positive duration and a token limit from 1 to 3500")
    try:
        main(args)
    except BlockingIOError:
        sys.exit("Another fit holds the local worker lock")
    except Unavailable as exc:
        sys.exit(str(exc))
