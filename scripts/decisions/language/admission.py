"""Decide when the cost of an offline fit is justified and the host has room."""
import http.client
import json
import math
import os
import time

from cohort import Unavailable, query
from reader import free_bytes

TRAFFIC = """
SELECT json_build_object(
    'current', (SELECT manifest_digest FROM decisions.learning_runs
                WHERE point = :'point' AND variant = :'variant' AND axis = :'axis'
                ORDER BY id DESC LIMIT 1),
    'current_id', (SELECT id FROM decisions.learning_runs
                WHERE point = :'point' AND variant = :'variant' AND axis = :'axis'
                ORDER BY id DESC LIMIT 1),
    'late', count(*) FILTER (WHERE server_outcome IS DISTINCT FROM 'ok'
         OR client_outcome IS DISTINCT FROM 'ok' OR prompt_ms IS NULL OR prompt_ms > 2500
         OR server_us IS NULL OR server_us > 2400000),
    'recent', count(*)
)
FROM decisions.lesson_prompt_timings
WHERE observed_at BETWEEN now() - interval '2 minutes' AND now() - interval '2 seconds';
"""


def inspect(path):
    connection = http.client.HTTPConnection("127.0.0.1", 9989, timeout=2)
    try:
        connection.request("GET", path)
        response = connection.getresponse()
        if response.status != 200:
            raise Unavailable("Mike health is unavailable")
        data = json.loads(response.read(1 << 20))
        if not isinstance(data, dict):
            raise Unavailable("Unexpected response from Mike")
        return data
    except (http.client.HTTPException, OSError, ValueError) as exc:
        raise Unavailable("Cannot verify local service health") from exc
    finally:
        connection.close()


def check_idle():
    data = inspect("/api/diagnostics/memory?top=1")
    if data.get("over_byte_budget") is not False:
        raise Unavailable("Mike needs spare memory or its memory budget is unknown")
    active = data.get("in_flight_count")
    if type(active) is not int or active < 0:
        raise Unavailable("Cannot verify in-flight requests")
    if active:
        raise Unavailable("Mike has requests in flight")


def check_services():
    data = inspect("/api/health")
    try:
        if data["status"] != "ok" or data["persistence"]["reachable"] is not True:
            raise Unavailable("Mike or its capture database is degraded")
        if data["embedding"]["reachable"] is not True:
            raise Unavailable("Embedding service is unavailable")
        if (data["rerank"]["enabled"] is not False
                and (data["rerank"]["enabled"] is not True or data["rerank"]["state"] != "ok")):
            raise Unavailable("Reranking is degraded")
    except (KeyError, TypeError) as exc:
        raise Unavailable("Cannot verify local service health") from exc


def capacity(before_loading):
    available = free_bytes()
    required = (16 if before_loading else 4) << 30
    if available < required:
        raise Unavailable(f"Need {required >> 30} GiB available, have {available / (1 << 30):.1f}")
    cores = min(os.cpu_count() or 1, len(os.sched_getaffinity(0)))
    if os.getloadavg()[0] > 0.75 * cores:
        raise Unavailable("One-minute load exceeds 75% of available CPUs")


class Guard:
    def __init__(self, job, require_current=True, loading_model=True):
        self.loading_model = loading_model
        self.job = job
        self.require_current = require_current
        self.next_check = 0
        self.next_idle_check = 0

    def __call__(self, force=False, before_loading=False):
        now = time.monotonic()
        if force or now >= self.next_idle_check:
            check_idle()
            self.next_idle_check = now + 5
        if not force and now < self.next_check:
            return
        capacity(self.loading_model and (before_loading or not self.next_check))
        check_services()
        [traffic] = query(TRAFFIC, **{k: self.job[k] for k in ("point", "variant", "axis")})
        if self.require_current and (traffic["current"] != self.job["manifest_digest"]
                                     or traffic["current_id"] != self.job["id"]):
            raise Unavailable("Newer evidence superseded the queued comparison")
        if not 0 <= traffic["late"] <= traffic["recent"] or traffic["late"] * 20 > traffic["recent"]:
            raise Unavailable("Over 5% of recent prompt calls missed the budget or failed")
        self.next_check = time.monotonic() + 30


def fit_reason(job, previous):
    """Cheap counts before reading raw text. Replay rechecks after exclusions."""
    policy, train = job["policy"], job["train"]
    minimum = policy["min_class_examples"]
    answers = train["by_answer"]
    if len(answers) < 2 or min(answers.values()) < minimum:
        return f"Need at least two training classes with {minimum} cases each"
    if job["calibration"]["cases"] < minimum or job["calibration"]["groups"] < 2:
        return f"Need {minimum} calibration cases across at least two groups"
    if job["test"]["groups"] < policy["min_test_groups"]:
        return f"Need {policy['min_test_groups'] - job['test']['groups']} more test groups"
    if previous is None or job.get('prior_invalid'):
        return None
    # The curve is from validation only. A flat or unknown curve waits for
    # another training cohort of the same size. Rising curves refit sooner.
    curve = previous["scores"]["frozen"]["learning_curve"]
    rising = len(curve) >= 2 and curve[-1]["calibration_correct"] > curve[0]["calibration_correct"]
    used = previous["matched"] if previous["comparison"] == "same_examples" else previous["available_text"]
    groups = used["train"]["groups"]
    needed = math.ceil(groups / 4) if rising else groups
    if job["fresh"] < needed:
        return f"Need {needed - job['fresh']} more new independent training groups"
    return None
