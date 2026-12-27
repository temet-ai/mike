"""Does a cross encoder order the lessons of a request better than Mike's prompt match? Counts only, no activation."""
import argparse
import json
import statistics
import sys
from collections import Counter
from datetime import datetime, timedelta

from . import evidence, measure, scorers
from .evidence import Unavailable

VERSION = 1
HELD_OUT_DAYS = 7
# Below this many of either answer the development part chooses nothing and the first challenger is used.
ENOUGH_TO_CHOOSE = 5


def split(cohort, test_from=None):
    """The newest week is held out whole. Development keeps only families and answers that owe it nothing."""
    if not cohort.requests:
        raise Unavailable("No settled lesson can be compared")
    newest = max(r.asked_at for r in cohort.requests)
    test_from = test_from or newest - timedelta(days=HELD_OUT_DAYS)
    held_out = [r for r in cohort.requests if r.asked_at >= test_from]
    families = {r.family for r in held_out}
    development, dropped = [], Counter()
    for request in cohort.requests:
        if request.asked_at >= test_from:
            continue
        if request.family in families:
            dropped["family_is_held_out"] += len(request.settled)
        elif any(s.known_at >= test_from for s in request.settled):
            dropped["known_too_late"] += len(request.settled)
        else:
            development.append(request)
    return test_from, development, held_out, dropped


def scored(requests, by_scorer):
    """Every scorer gives every lesson of every request a number, or there is no comparison."""
    cases, choices = [], []
    for request in requests:
        texts = [c.text for c in request.candidates]
        numbers = {s.name: s.score(request.task, texts, request.before) for s in by_scorer}
        if any(len(values) != len(texts) for values in numbers.values()):
            raise Unavailable("A scorer left a lesson out")
        place = {c.lesson: i for i, c in enumerate(request.candidates)}
        for one in request.settled:
            own = {name: values[place[one.lesson]] for name, values in numbers.items()}
            for name, value in (("recorded_score", one.recorded_score), ("stored_match", one.stored_match)):
                if value is not None:
                    own[name] = value
            cases.append(measure.Case(request.family, one.arm, one.applied, one.on_topic, own))
        if request.has_a_choice:
            choices.append(measure.Choice(
                request.family, request.budget, numbers, tuple(c.was_sent for c in request.candidates),
                {place[s.lesson]: s.applied for s in request.settled}))
    return cases, choices


def choose(cases, names):
    """Pick a challenger on the development part. The held-out part never has a say."""
    answers = Counter(c.applied for c in cases)
    results = {name: measure.separation(cases, name) for name in names}
    if min(answers[True], answers[False]) < ENOUGH_TO_CHOOSE or None in results.values():
        return names[0], "default", results
    return max(names, key=lambda name: results[name]), "development", results


def missing(cases, choices, policy):
    """What the held-out part still lacks under the policy the lesson trainer itself runs with."""
    families, each = policy.get("min_test_groups"), policy.get("min_class_examples")
    if not families or not each:
        return ["The lesson trainer has recorded no policy to hold this to"]
    found = measure.support(cases)
    lacks = []
    if found["families"] < families:
        lacks.append(f"{families - found['families']} more session families")
    for arm in evidence.ARMS:
        for answer, count in found[arm].items():
            if count < each:
                lacks.append(f"{each - count} more {arm} lessons that {answer.replace('_', ' ')}")
    with_choice = len({c.family for c in choices if c.settled})
    if with_choice < families:
        lacks.append(f"{families - with_choice} more session families with a request where only some lessons were sent")
    return lacks


def verdict(whole, by_slice, budget, policy):
    low, high = whole["gain_interval_95"] or (None, None)
    net = budget["net_gain_interval_95"]
    if low is None or net is None:
        return "no_difference_shown"
    if high < 0 or net[1] < 0:
        return "challenger_worse"
    loses_an_arm = any((by_slice[arm]["gain"] or 0) < 0 for arm in evidence.ARMS)
    if low > 0 and whole["gain"] >= policy.get("min_gain", 0) and net[0] >= 0 and not loses_an_arm:
        return "challenger_better"
    return "no_difference_shown"


def baseline_check(cases, baseline):
    """How far the rebuilt prompt match is from the one the trainer stored for the same lesson and prompt."""
    apart = [abs(c.scores[baseline] - c.scores["stored_match"]) for c in cases if "stored_match" in c.scores]
    return {"cases": len(apart), "median_difference": statistics.median(apart) if apart else None,
            "largest_difference": max(apart, default=None)}


def left_out(cohort):
    report = {}
    for (arm, reason, answer), count in sorted(cohort.left_out.items()):
        row = report.setdefault(arm, {}).setdefault(reason, {"applied": 0, "did_not_apply": 0})
        row["applied" if answer == "true" else "did_not_apply"] += count
    return report


def heading(cohort, state):
    return {"version": VERSION, "state": state, "activates": False, "evidence_digest": cohort.digest,
            "settled_lessons": cohort.evidence, "left_out": left_out(cohort)}


def measured(cases, choices, baseline, challenger):
    recorded = [c for c in cases if "recorded_score" in c.scores]
    return {**measure.compared(cases, baseline, challenger),
            "slices": {name: measure.compared(rows, baseline, challenger)
                       for name, rows in measure.slices(cases).items()},
            "against_the_score_mike_recorded": measure.compared(recorded, "recorded_score", challenger),
            "same_number_of_lessons": measure.at_budget(choices, baseline, challenger)}


def run(baseline, challengers, load=evidence.load, test_from=None):
    """Compare on what is settled now. `challengers` in order of preference: the first is used when development
    cannot choose. Returns counts, never words or ids."""
    cohort = load()
    test_from, development, held_out, dropped = split(cohort, test_from)
    everyone = [baseline, *challengers]
    if len({s.name for s in everyone}) != len(everyone):
        raise Unavailable("Two scorers have the same name")
    early, _ = scored(development, everyone)
    name, chosen_on, results = choose(early, [c.name for c in challengers])
    # The forms that were not chosen never see the held-out part.
    late, choices = scored(held_out, [baseline, *(c for c in challengers if c.name == name)])
    if load().digest != cohort.digest:
        raise Unavailable("The evidence changed during the comparison. Run it again")
    report = measured(late, choices, baseline.name, name)
    lacks = missing(late, choices, cohort.policy)
    result = "insufficient" if lacks else verdict(
        report, report["slices"], report["same_number_of_lessons"], cohort.policy)
    return {**heading(cohort, "compared"), "verdict": result, "still_needed": lacks,
            "baseline": baseline.name, "challenger": name, "challenger_chosen_on": chosen_on,
            "models": {s.name: s.model for s in everyone},
            "development": {"support": measure.support(early), "separation": results, "dropped": dict(dropped)},
            "held_out_from": test_from.isoformat(), "held_out": report,
            "rebuilt_baseline": baseline_check([*early, *late], baseline.name),
            "milliseconds": {s.name: measure.milliseconds(s.seconds) for s in everyone}}


def check(cohort, test_from=None):
    """Support without scoring anything, so without waking a model."""
    test_from, development, held_out, dropped = split(cohort, test_from)

    def cases(requests):
        return [measure.Case(r.family, s.arm, s.applied, s.on_topic, {}) for r in requests for s in r.settled]

    choices = [measure.Choice(r.family, r.budget, {}, (), {s.lesson: s.applied for s in r.settled})
               for r in held_out if r.has_a_choice]
    return {**heading(cohort, "checked"), "still_needed": missing(cases(held_out), choices, cohort.policy),
            "development": {"support": measure.support(cases(development)), "dropped": dict(dropped)},
            "held_out_from": test_from.isoformat(), "held_out": {"support": measure.support(cases(held_out))}}


def instant(value):
    at = datetime.fromisoformat(value)
    if at.utcoffset() is None:
        raise argparse.ArgumentTypeError("give the time an offset, such as 2026-12-20T00:00:00+02:00")
    return at


def report_for(args):
    if args.check or args.unless or args.if_supported:
        cohort = evidence.load()
        if args.unless == cohort.digest:
            return heading(cohort, "unchanged")
        support = check(cohort, args.test_from)
        if args.check or (args.if_supported and support["still_needed"]):
            return support
    for url in (args.reranker, args.embedder):
        scorers.local(url)
    budget = scorers.Budget(args.seconds, scorers.live_prompts_are_late)
    first = scorers.CrossEncoder(budget, args.reranker)
    whole = scorers.CrossEncoder(budget, args.reranker, whole=True, model=first.model)
    return run(scorers.PromptMatch(budget, args.embedder), [first, whole], test_from=args.test_from)


def main(argv=None):
    parser = argparse.ArgumentParser(prog="lesson_pairs", description=__doc__)
    parser.add_argument("--check", action="store_true", help="report the support only and start no model")
    parser.add_argument("--unless", metavar="DIGEST", help="do nothing when evidence_digest is still this one")
    parser.add_argument("--if-supported", action="store_true",
                        help="score only once the held-out part has all it needs, and report the support until then")
    parser.add_argument("--test-from", type=instant, help="start of the held-out part (default: the newest 7 days)")
    parser.add_argument("--seconds", type=float, default=120, help="time limit for all scoring together")
    parser.add_argument("--reranker", default=scorers.RERANKER)
    parser.add_argument("--embedder", default=scorers.EMBEDDER)
    try:
        report, status = report_for(parser.parse_args(argv)), 0
    except Unavailable as exc:
        state = "postponed" if isinstance(exc, scorers.Busy) else "unavailable"
        report, status = {"version": VERSION, "state": state, "activates": False, "reason": str(exc)}, 2
    print(json.dumps(report, indent=2, allow_nan=False))
    return status


if __name__ == "__main__":
    sys.exit(main())
