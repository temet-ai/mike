"""Settled lessons with the exact words their decision was given. Nothing here is written to disk."""
import hashlib
import json
import subprocess
from collections import Counter
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path

SQL = Path(__file__).resolve().parent / "cohort.sql"
ARMS = ("supplied", "withheld")
# What a decision did with a lesson. "not_yet": it found the lesson to be about the work, at the wrong moment.
ACTIONS = {"sent", "held", "not_yet"}


class Unavailable(Exception):
    """No comparison can be made on what is recorded now."""


@dataclass(frozen=True)
class Candidate:
    lesson: int
    text: str
    was_sent: bool


@dataclass(frozen=True)
class Settled:
    """A lesson whose session showed whether it applied."""
    id: int
    lesson: int
    arm: str
    applied: bool
    # The decision judged the lesson to be about the work.
    on_topic: bool
    known_at: datetime
    # The score this lesson was sent with, and the prompt match in the trainer's own example, where there is one.
    recorded_score: float | None = None
    stored_match: float | None = None


@dataclass(frozen=True)
class Request:
    key: str
    family: str
    asked_at: datetime
    task: str
    before: tuple
    candidates: tuple
    settled: tuple

    @property
    def budget(self):
        """How many lessons this decision spent. An ordering may not spend more."""
        return sum(c.was_sent for c in self.candidates)

    @property
    def has_a_choice(self):
        return 0 < self.budget < len(self.candidates)


@dataclass(frozen=True)
class Cohort:
    requests: tuple
    left_out: Counter
    evidence: int
    policy: dict = field(default_factory=dict)
    digest: str = ""


def query(sql):
    settings = "-c statement_timeout=5000 -c lock_timeout=2000 -c default_transaction_read_only=on"
    try:
        done = subprocess.run(
            ["docker", "exec", "-i", "-e", "PGOPTIONS=" + settings, "armitage-pg", "psql", "-U", "mike_adhoc",
             "-d", "claude_proxy", "-XqAt", "-v", "ON_ERROR_STOP=1"],
            input=sql.encode(), capture_output=True, timeout=20, check=False)
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise Unavailable("The capture database could not be asked") from exc
    if done.returncode:
        # The message of the database can quote words, so it stays here.
        raise Unavailable("The settled lessons could not be read: check migrations, access and query time")
    return [json.loads(line) for line in done.stdout.splitlines()]


def moment(value):
    at = datetime.fromisoformat(value)
    if at.utcoffset() is None:
        raise Unavailable("A time has no offset")
    return at


def request_from(row):
    """One recorded decision, or the reason it cannot be compared."""
    candidates = row["candidates"] or []
    if any(not c["stands"] for c in candidates):
        return None, "candidate_left_out"
    if any(not (c["text"] or "").strip() for c in candidates):
        return None, "candidate_text_missing"
    if any(c["action"] not in ACTIONS for c in candidates):
        return None, "candidate_fate_unknown"
    lessons = {c["lesson"] for c in candidates}
    if len(lessons) != len(candidates) or not lessons.issuperset(s["lesson"] for s in row["settled"]):
        raise Unavailable("A decision does not list its lessons once each")
    settled = []
    for one in row["settled"]:
        if one["applied"] not in ("true", "false") or one["arm"] not in ARMS:
            raise Unavailable("An outcome is neither yes nor no")
        settled.append(Settled(one["id"], one["lesson"], one["arm"], one["applied"] == "true",
                               one["action"] in ("sent", "not_yet"), moment(one["known_at"]),
                               one.get("recorded_score"), one.get("stored_match")))
    before = tuple(t for t in (row["earlier_ask"], row["last_action"]) if t and t.strip())
    return Request(row["request"], row["family"], moment(row["asked_at"]), row["task"], before,
                   tuple(Candidate(c["lesson"], c["text"], c["action"] == "sent") for c in candidates),
                   tuple(settled)), None


def build(lines):
    if not lines:
        raise Unavailable("The settled lessons could not be read")
    head, *rows = lines
    left_out = Counter()
    for why in head["left_out"]:
        left_out[why["arm"], why["reason"], why["answer"]] += why["cases"]
    requests, seen = [], set()
    for row in rows:
        request, reason = request_from(row)
        if reason:
            left_out.update((s["arm"], reason, s["applied"]) for s in row["settled"])
            continue
        ids = {s.id for s in request.settled}
        if len(ids) != len(request.settled) or ids & seen:
            raise Unavailable("One outcome belongs to two decisions")
        seen |= ids
        requests.append(request)
    kept = sum(len(r.settled) for r in requests)
    if kept + left_out.total() != head["evidence"]:
        raise Unavailable("Some settled lessons are neither compared nor explained")
    # Only what is compared, and the bar it is held to. A new case that is left out changes no result.
    frozen = json.dumps([head["policy"], [r for r in rows if r["request"] in {q.key for q in requests}]],
                        sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    return Cohort(tuple(requests), left_out, head["evidence"], head["policy"] or {},
                  hashlib.sha256(frozen.encode()).hexdigest())


def load():
    return build(query(SQL.read_text()))
