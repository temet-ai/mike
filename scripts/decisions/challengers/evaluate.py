"""Fit on training rows, choose on calibration, and report paired test errors."""
import time
from collections import Counter

from . import calibration as confidence
from . import data, learners
from .calibration import MIN_PROBABILITY


def baseline(head, x, y):
    import numpy as np

    m = head["model"]
    if (m["kind"] != "yes_no" or not m["temperature"] > 0
            or len(m["weights"]) != 1 or len(m["base"]) != 1):
        raise data.Unsupported("Unsupported baseline")
    score = (x @ np.asarray(m["weights"][0]) + m["base"][0]) / m["temperature"]
    held = score[-len(y):]
    correct = int(((held > 0) == y).sum())
    losses = np.logaddexp(0, held) - held * y
    loss = float(np.mean(np.minimum(losses, -np.log(MIN_PROBABILITY))))
    if (not np.isfinite(score).all() or correct != head["expected_right"]
            or abs(loss - head["expected_loss"]) > 1e-8):
        raise data.Unsupported("Saved test score did not reproduce")
    return np.exp(-np.logaddexp(0, -score))


def interval(families, change):
    import numpy as np

    _, idx, sizes = np.unique(families, return_inverse=True, return_counts=True)
    count = len(sizes)
    if count < 2:
        return None
    gains = np.bincount(idx, weights=change)
    rng = np.random.default_rng(718)
    draws = []
    for _ in range(100):
        picked = rng.integers(count, size=(100, count))
        draws.append(gains[picked].sum(axis=1) / sizes[picked].sum(axis=1))
    return (100 * np.quantile(np.concatenate(draws), [0.025, 0.975])).round(2).tolist()


def metrics(y, p, reference):
    import numpy as np

    ok, old = (p > 0.5) == y, (reference > 0.5) == y
    return {
        "right": int(ok.sum()), "fixed": int((ok & ~old).sum()),
        "new_errors": int((~ok & old).sum()),
        "false_yes": int(((p > 0.5) & (y == 0)).sum()),
        "false_no": int(((p <= 0.5) & (y == 1)).sum()),
        "log_loss": float(-np.log(np.clip(np.where(y == 1, p, 1 - p), MIN_PROBABILITY, 1)).mean()),
        "brier": float(np.square(y - p).mean()),
    }


def section(rows, scores, positions, paired):
    import numpy as np

    if not positions:
        return {"cases": 0, "families": 0}
    families = [rows[i]["family"] for i in positions]
    y = data.labels(rows)[positions]
    old = scores["saved"][positions]
    detail = {}
    for name, probabilities in scores.items():
        p = probabilities[positions]
        stats = metrics(y, p, old)
        if paired and name != "saved":
            change = ((p > 0.5) == y).astype(int) - ((old > 0.5) == y)
            stats["change_pp"] = round(100 * float(np.mean(change)), 2)
            stats["paired_95_pp"] = interval(families, change)
        detail[name] = stats
    return {"cases": len(y), "positive": int(y.sum()), "families": len(set(families)),
            "methods": detail}


def assess(rows, probabilities, paired=False):
    subsets = {"all": list(range(len(rows))), "approved": []}
    for i, row in enumerate(rows):
        if row["approved"]:
            subsets["approved"].append(i)
        subsets.setdefault(row["source"], []).append(i)
    return {name: section(rows, probabilities, indices, paired)
            for name, indices in subsets.items()}


def nominate(calibration):
    # Exploratory nomination only. Keep the incumbent on ties and when there
    # is no independent calibration evidence on the intended population.
    direct = calibration["approved"]
    if (direct["families"] < 2 or not 0 < direct["positive"] < direct["cases"]):
        return None
    all_scores = calibration["all"]["methods"]
    scores = direct["methods"]
    eligible = [m for m, v in scores.items() if v["right"] > scores["saved"]["right"]
                and v["log_loss"] < scores["saved"]["log_loss"]
                and all_scores[m]["right"] >= all_scores["saved"]["right"]]
    return min(eligible, key=lambda m: (scores[m]["log_loss"], m), default="saved")


def rescaled(cal, test, scores, raw):
    """Compare log loss before and after one temperature per challenger.

    The fit sees calibration rows only. The saved model already has its own
    temperature and stays as it is. Nothing here feeds the nomination.
    """
    split, y = len(cal), data.labels(cal)
    if not confidence.supported(y, [r["family"] for r in cal]):
        return {"state": "declined",
                "reason": "Calibration needs both answers from at least two families each"}
    fitted = {m: confidence.fit(p[:split], y) for m, p in scores.items() if m != "saved"}
    scaled = {m: confidence.scale(scores[m], t) for m, t in fitted.items()}
    scaled["saved"] = scores["saved"]
    after = {"calibration": assess(cal, {m: p[:split] for m, p in scaled.items()}),
             "test": assess(test, {m: p[split:] for m, p in scaled.items()})}

    def losses(part, population, method):
        old, new = (r[part][population].get("methods") for r in (raw, after))
        return old and {"raw": old[method]["log_loss"], "scaled": new[method]["log_loss"],
                        "saved": old["saved"]["log_loss"]}

    return {"state": "fitted", "methods": {
        m: {"temperature": t, "at_limit": confidence.at_limit(t),
            "log_loss": {part: {population: losses(part, population, m)
                                for population in ("all", "approved")} for part in after}}
        for m, t in fitted.items()}}


def compare(cohort, related):
    train, cal, test = (cohort.parts[p] for p in data.PARTS)
    model = cohort.meta["model"]
    evaluation = data.matrix(cal + test, model)
    reference = baseline(cohort.meta, evaluation, data.labels(test))
    primary = data.task(train, model)
    extras, auxiliary = {}, []
    for other in related:
        rows = cohort.related(other)
        if not all(len({r["family"] for r in rows if r["target"] == label}) >= 2
                   for label in ("true", "false")):
            continue
        try:
            auxiliary.append(data.task(rows, model, auxiliary=True))
        except data.Unsupported:
            continue
        extras[other.scope] = {"run": other.meta["run_id"], "cases": len(rows)}
    started = time.monotonic()
    scores = learners.predict(*primary, evaluation, auxiliary)
    elapsed = round(time.monotonic() - started, 3)
    if not scores:
        raise data.Unsupported("No supported challenger")
    scores["saved"] = reference
    assessment = assess(cal, {k: p[:len(cal)] for k, p in scores.items()})
    choice = nominate(assessment)
    held_out = assess(test, {k: p[len(cal):] for k, p in scores.items()}, paired=True)
    return {
        "train": dict(Counter(r["source"] for r in train)), "auxiliary": extras,
        "fit_and_predict_seconds": elapsed, "calibration": assessment,
        "calibration_choice": choice, "comparison": "offline_unthresholded",
        "test": held_out,
        "temperature_scaling": rescaled(cal, test, scores,
                                        {"calibration": assessment, "test": held_out}),
    }
