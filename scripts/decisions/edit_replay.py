"""Predict a masked editor from earlier file activity, separately from ambiguous shell changes."""
import json
import math
from collections import defaultdict, deque
from dataclasses import dataclass
from datetime import datetime, timezone
from hashlib import sha256
from pathlib import Path

import numpy as np


@dataclass
class Example:
    at: float
    known: float
    family: str
    features: np.ndarray
    target: int
    recent: int
    path_rule: int


def features(history, event):
    age = float(event["started"]) - history[-1][0]
    same = sum(r["path"] == event["path"] for _, r in history)
    near = sum(r["folder"] == event["folder"] for _, r in history)
    return [1, -math.log1p(age), math.log1p(len(history)), math.log1p(same),
            math.log1p(near), int(history[-1][1]["edit"]), int(same > 0), int(near > 0)]


def examples(events):
    prior = defaultdict(lambda: defaultdict(deque))
    receipts = iter(sorted(events, key=lambda x: (float(x["known"]), int(x["id"]))))
    earlier = next(receipts, None)
    for event in sorted(events, key=lambda x: float(x["started"])):
        if event["edit"] != "1":
            continue
        when = float(event["started"])
        while earlier and float(earlier["known"]) < when:
            scope = earlier["machine_uuid"], earlier["project_id"]
            prior[scope][earlier["session_id"]].append((float(earlier["known"]), earlier))
            earlier = next(receipts, None)
        active = prior[event["machine_uuid"], event["project_id"]]
        for session in list(active):
            while active[session] and active[session][0][0] < when - 600:
                active[session].popleft()
            if not active[session]:
                del active[session]
        # The identity of the author and all current command details stay masked.
        # No known candidate is a distinct possible result, even for a single choice.
        sessions = sorted(active, key=lambda s: active[s][-1][0], reverse=True)
        if not sessions:
            continue
        matrix = [features(active[s], event) for s in sessions]
        pick = max(range(len(sessions)), key=lambda i: (matrix[i][6], matrix[i][7]))
        matrix.append([0] * len(matrix[0]))
        target = next((i for i, s in enumerate(sessions) if s == event["session_id"]), len(sessions))
        yield Example(when, float(event["known"]), event["family"], np.asarray(matrix), target, 0, pick)


def split(rows, boundary):
    test = [row for row in rows if row.at >= boundary]
    held = {row.family for row in test}
    train = [row for row in rows if row.at < boundary and row.known < boundary and row.family not in held]
    return train, test


def fit(rows):
    # Conditional logit on anonymous candidates. Parameters apply to all sessions.
    weights = np.zeros(rows[0].features.shape[1])
    x = np.concatenate([r.features for r in rows])
    offsets = np.cumsum([0] + [len(r.features) for r in rows[:-1]])
    targets = offsets + np.array([r.target for r in rows])
    lengths = np.diff(np.append(offsets, len(x)))
    for epoch in range(180):
        score = x @ weights
        exp = np.exp(score - np.repeat(np.maximum.reduceat(score, offsets), lengths))
        prob = exp / np.repeat(np.add.reduceat(exp, offsets), lengths)
        prob[targets] -= 1
        weights -= 0.25 * (x.T @ prob / len(rows) + .003 * weights)
    return weights


def interval(changes, groups):
    totals = defaultdict(lambda: [0, 0])
    for change, group in zip(changes, groups):
        totals[group][0] += change
        totals[group][1] += 1
    values = np.array(list(totals.values()))
    indices = np.random.default_rng(718).integers(len(values), size=(5000, len(values)))
    draws = values[indices].sum(axis=1)
    return list(np.round(np.quantile(draws[:, 0] / draws[:, 1], [.025, .975]), 5))


def compare(rows, predictors):
    correct = {key: np.array([int(guess(r) == r.target) for r in rows]) for key, guess in predictors.items()}
    groups = [r.family for r in rows]
    report = dict(cases=len(rows), families=len(set(groups)), correct={k:int(a.sum()) for k,a in correct.items()})
    for k, a in correct.items():
        if k != "refit":
            delta = correct["refit"] - a
            report[k] = dict(gain=round(float(delta.mean()), 5), wins=int((delta > 0).sum()),
                             losses=int((delta < 0).sum()), interval=interval(delta, groups))
    return report


def evaluate(raw, boundary):
    data = json.loads(raw)
    if not data["start"] < boundary < data["cutoff"]:
        raise ValueError("Test boundary outside the cohort")
    rows = list(examples(data["events"]))
    train, test = split(rows, boundary)
    if not train or not test:
        raise ValueError("No independent training or test cases")
    initial, _ = split(train, train[len(train)//2].at)
    if not initial:
        raise ValueError("No independent initial training cases")
    def learned(sample):
        weights = fit(sample)
        return lambda r: int(np.argmax(r.features @ weights))
    predictors = {"most_recent":lambda r:r.recent, "path_then_folder":lambda r:r.path_rule,
                  "initial_fit":learned(initial), "refit":learned(train)}
    subsets = {"all":test, "multiple_prior_sessions":[r for r in test if len(r.features)>2],
               "editor_in_candidates":[r for r in test if r.target < len(r.features)-1],
               "editor_missing":[r for r in test if r.target == len(r.features)-1],
               "latest_week":[r for r in test if r.at >= data["cutoff"] - 7*86400]}
    return dict(snapshot=sha256(raw).hexdigest(), test_from=datetime.fromtimestamp(boundary, timezone.utc).isoformat(),
                verified_edits=sum(r["edit"]=="1" for r in data["events"]), with_candidates=len(rows),
                initial_training=len(initial), refit_training=len(train), groups=len({r.family for r in train}),
                excluded_for_time_or_group=len(rows)-len(train)-len(test),
                tests={k:compare(s,predictors) for k,s in subsets.items() if s})


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("snapshot", type=Path)
    parser.add_argument("test_from", type=datetime.fromisoformat)
    args = parser.parse_args()
    if not args.test_from.tzinfo:
        parser.error("test_from must include a UTC offset")
    print(json.dumps(evaluate(args.snapshot.read_bytes(),args.test_from.timestamp()),indent=2))
