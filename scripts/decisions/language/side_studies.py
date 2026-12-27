"""Small, isolated CPU comparisons and a paced local reranking check."""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import admission
import cohort

HERE = Path(__file__).resolve().parent.parent


def invoke(script, options, timeout):
    limits = dict(os.environ, OPENBLAS_NUM_THREADS="1", OMP_NUM_THREADS="1",
                  MKL_NUM_THREADS="1", CUDA_VISIBLE_DEVICES="")
    result = subprocess.run([sys.executable, "-B", str(HERE / script), *options],
                            env=limits, capture_output=True, timeout=timeout)
    if not result.stdout or result.returncode not in (0, 2):
        raise cohort.Unavailable("The offline study could not run")
    return json.loads(result.stdout)


def numeric(_root):
    rows = invoke("compare-methods", ["--one"], 75)
    return [{"run": row["run_id"], "state": row["state"]} for row in rows]


def fast_reader(_root):
    report = invoke("language/fast_reader.py", ["--one", "--reconstruct-vectors"], 60)
    return {k: report[k] for k in ("state", "run_id") if k in report}


def lessons(root):
    path = root / "lesson-pairs.json"
    options = ["--if-supported", "--seconds", "55"]
    build = cohort.digest({f.name: f.read_text() for f in sorted((HERE / "lesson_pairs").iterdir())
                           if f.suffix in (".py", ".sql")})
    if path.is_file() and not path.is_symlink():
        earlier = json.loads(path.read_text())
        if earlier.get("software") == build:
            options.extend(["--unless", earlier["evidence_digest"]])
    report = invoke("lesson_pairs", options, 140)
    if report["state"] in ("checked", "compared") and report["activates"] is False:
        with tempfile.NamedTemporaryFile(mode="w", dir=root, delete=False) as output:
            try:
                json.dump(dict(report, software=build), output, allow_nan=False)
                output.flush()
                os.replace(output.name, path)
            finally:
                Path(output.name).unlink(missing_ok=True)
    return {k: report[k] for k in ("state", "verdict", "still_needed") if k in report}


def sweep(args, root):
    results = {}
    for name, study in (("numeric", numeric), ("fast_reader", fast_reader), ("lessons", lessons)):
        try:
            if args.pause_file and args.pause_file.exists():
                raise cohort.Unavailable("The local worker is paused")
            admission.capacity(False)
            admission.check_services()
            if name == "lessons":
                admission.check_idle()
            results[name] = study(root)
        except cohort.Unavailable as exc:
            results[name] = {"state": "postponed", "reason": str(exc)}
        except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError) as exc:
            results[name] = {"state": "retry", "reason": type(exc).__name__}
    return results
