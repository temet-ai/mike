"""Compare two orderings on the same settled lessons. A lesson nobody settled is counted as unknown, never as a no."""
import random
import statistics
from collections import Counter, defaultdict
from dataclasses import dataclass

from .evidence import ARMS

DRAWS = 2000


@dataclass(frozen=True)
class Case:
    """One settled lesson with the number each scorer gave it."""
    family: str
    arm: str
    applied: bool
    on_topic: bool
    scores: dict


@dataclass(frozen=True)
class Choice:
    """One request in which some lessons were sent and some were not, with every lesson's numbers."""
    family: str
    budget: int
    scores: dict
    was_sent: tuple
    # Position in the candidate list to whether that lesson applied. The other lessons are not settled.
    settled: dict


def separation(cases, name):
    """The chance that a lesson that applied scores above one that did not, both from the same arm.

    A supplied lesson can have caused the very work that shows it applied, so the arms are never compared with
    each other. One half is chance.
    """
    wins = pairs = 0
    for arm in ARMS:
        yes = [c.scores[name] for c in cases if c.arm == arm and c.applied]
        no = [c.scores[name] for c in cases if c.arm == arm and not c.applied]
        pairs += len(yes) * len(no)
        wins += sum((a > b) + (a == b) / 2 for a in yes for b in no)
    return wins / pairs if pairs else None


def interval(values):
    ordered = sorted(values)
    return [ordered[int(0.025 * len(ordered))], ordered[int(0.975 * len(ordered)) - 1]]


def resampled(rows, measure, seed=718):
    """The spread of a measure when whole session families are drawn again. None where too few draws settle it."""
    families = defaultdict(list)
    for row in rows:
        families[row.family].append(row)
    groups = [families[key] for key in sorted(families)]
    if len(groups) < 2:
        return None
    rng = random.Random(seed)
    drawn = [measure([row for group in rng.choices(groups, k=len(groups)) for row in group]) for _ in range(DRAWS)]
    known = [value for value in drawn if value is not None]
    return interval(known) if len(known) >= 0.9 * DRAWS else None


def gain(cases, baseline, challenger):
    before, after = separation(cases, baseline), separation(cases, challenger)
    return None if before is None else after - before


def support(cases):
    count = Counter((c.arm, c.applied) for c in cases)
    return {"cases": len(cases), "families": len({c.family for c in cases}),
            **{arm: {"applied": count[arm, True], "did_not_apply": count[arm, False]} for arm in ARMS}}


def compared(cases, baseline, challenger):
    return {"support": support(cases),
            "separation": {name: separation(cases, name) for name in (baseline, challenger)},
            "gain": gain(cases, baseline, challenger),
            "gain_interval_95": resampled(cases, lambda rows: gain(rows, baseline, challenger))}


def slices(cases):
    """The cases an average hides.

    In withheld, a lesson that applied is one Mike missed. In wrong_time, the lessons that did not apply are the
    hard ones: the decision found them to be about the work. No score that is compared here picks either.
    """
    return {"supplied": [c for c in cases if c.arm == "supplied"],
            "withheld": [c for c in cases if c.arm == "withheld"],
            "wrong_time": [c for c in cases if c.applied or c.on_topic]}


def shown(choice, name):
    """The lessons an ordering would send with the number of lessons this decision sent. Ties keep the list's order."""
    scores = choice.scores[name]
    order = sorted(range(len(scores)), key=lambda i: (-scores[i], i))
    return set(order[:choice.budget])


def tally(choice, picked):
    known = [choice.settled.get(i) for i in picked]
    return Counter(applied=known.count(True), did_not_apply=known.count(False), unknown=known.count(None))


def net(choices, baseline, challenger):
    """Settled lessons gained that applied, less those gained that did not, per request."""
    if not choices:
        return None
    total = 0
    for choice in choices:
        before, after = tally(choice, shown(choice, baseline)), tally(choice, shown(choice, challenger))
        total += (after["applied"] - before["applied"]) - (after["did_not_apply"] - before["did_not_apply"])
    return total / len(choices)


def at_budget(choices, baseline, challenger):
    """What each ordering would have sent in the same requests, spending what the decision spent."""
    settled = Counter(applied for c in choices for applied in c.settled.values())
    report = {"requests": len(choices), "families": len({c.family for c in choices}),
              "lessons_sent": sum(c.budget for c in choices),
              "settled": {"applied": settled[True], "did_not_apply": settled[False]},
              "requests_with_both_answers": sum(len(set(c.settled.values())) == 2 for c in choices)}
    recorded = Counter()
    for choice in choices:
        recorded += tally(choice, {i for i, sent in enumerate(choice.was_sent) if sent})
    report["sent"] = {"recorded_decision": whole(recorded)}
    for name in (baseline, challenger):
        report["sent"][name] = whole(sum((tally(c, shown(c, name)) for c in choices), Counter()))
    report["requests_ordered_differently"] = sum(shown(c, baseline) != shown(c, challenger) for c in choices)
    report["net_gain_per_request"] = net(choices, baseline, challenger)
    report["net_gain_interval_95"] = resampled(choices, lambda rows: net(rows, baseline, challenger))
    return report


def whole(count):
    return {key: count[key] for key in ("applied", "did_not_apply", "unknown")}


def milliseconds(seconds):
    if not seconds:
        return None
    ordered = sorted(1000 * s for s in seconds)
    return {"calls": len(ordered), "median": round(statistics.median(ordered), 1),
            "p95": round(ordered[min(len(ordered) - 1, int(0.95 * len(ordered)))], 1)}
