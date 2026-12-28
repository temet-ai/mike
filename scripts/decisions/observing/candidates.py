"""Where the newest saved model of a question would act differently from what mike did, before any outcome is known.

The saved model is scored by the offline comparison of ../challengers, which first has to reproduce the test score
that mike saved with the run. Which decisions count is mike's own population query. Nothing here changes a model,
a threshold or a gate, and no answer leaves this module: callers get counts and the items that differ.
"""
import collections
import datetime
import math
import pathlib
import re

from challengers import data

from . import capture

REASON = "candidate_differs"
DAYS = 7
ROOT = pathlib.Path(__file__).resolve().parents[3]
POPULATION = ROOT / "crates/mike-base/src/llm/decisions/learning/sql/population.sql"
PICK = ROOT / "scripts/decisions/challengers/pick.sql"
PLACES = re.compile(r"\$(\d+)")
ANSWERS = ("true", "false")
AGREES, DIFFERS, ABSTAINS = "confident_agreement", "differs", "abstains"
NO_INPUTS, NO_LIVE_ANSWER = "no_inputs", "no_live_answer"
STATES = (AGREES, DIFFERS, ABSTAINS, NO_INPUTS, NO_LIVE_ANSWER)


class Uncompared(Exception):
    pass


def runs(points=(), axis=None):
    """The newest run of each question, where it saved a numeric yes/no model."""
    return [run for run in capture.run("pick", PICK.read_text())
            if (not points or run["point"] in points) and axis in (None, run["axis"])]


def name_of(run):
    return "/".join(run[part] for part in ("point", "variant", "axis"))


def compare(points=(), axis=None, days=DAYS, now=None, author=None):
    """(what each newest model would change, the reason for each that could not be compared). It never raises for
    one of them, so that a sample drawn for other reasons goes on without this one."""
    now = now or datetime.datetime.now(datetime.timezone.utc)

    def of(run):
        try:
            return run, compared(run["run_id"], days, now, author), None
        except (Uncompared, capture.Unreadable, OSError) as failed:
            return run, None, str(failed)

    try:
        found = runs(points, axis)
    except (capture.Unreadable, OSError) as failed:
        return [], {"every question": str(failed)}
    # Full proofs contend for the same evidence and can time out if read in parallel.
    answers = [of(run) for run in found]
    return ([one for _, one, _ in answers if one], {name_of(run): fault for run, _, fault in answers if fault})


def compared(run, days, now, author=None):
    head, tested = saved(run)
    since = max(now - datetime.timedelta(days=days), datetime.datetime.fromisoformat(head["test_from"]))
    rows = decisions(head, since, now, author)
    applied_alone(rows, head["model"])
    states = judged(rows, head, tested)
    return {"head": head, "since": since, "until": now, "rows": rows, "states": states,
            "author": author, "days": days}


def saved(run):
    found = capture.ask("candidate", run=run)
    if not found:
        raise Uncompared(f"run {run} has no saved model")
    head = found[0]
    if head["in_use"]:
        raise Uncompared("a learned model already answers this question")
    if head["policy"].get("whole_call"):
        raise Uncompared("mike applies the answers of this question only as a whole call")
    if head["today"] is None:
        raise Uncompared("mike has given no live answer since the test week of the run began")
    sql = (data.ROOT / "cohort.sql").read_text().replace(":'run_id'", capture.literal(run))
    proof = capture.run("candidate_cohort", sql)
    if not proof or proof[0].get("run_id") != run or head["run"] != run:
        raise Uncompared("the comparison did not return the requested run")
    try:
        cohort = data.validate(proof[0], proof[1:])
    except data.Unsupported as refused:
        raise Uncompared(str(refused)) from None
    meta = cohort.meta
    identity = ("point", "variant", "axis", "manifest_digest", "model_digest")
    if (any(head[key] != meta[key] for key in identity) or head["fitted_at"] != meta["finished_at"]
            or head["test_from"] != meta["windows"]["test_from"]):
        raise Uncompared("the saved model changed while reading its evidence")
    return {**head, **meta}, cohort.parts["test"]


def population(head, since, until):
    revision, by_rule = head["today"]["answerer_revision"], head["today"]["by_rule"]
    values = {"1": capture.literal(head["point"]), "2": capture.literal(head["variant"]),
              "3": capture.literal(head["axis"]), "4": f"{capture.literal(since.isoformat())}::timestamptz",
              "5": f"{capture.literal(until.isoformat())}::timestamptz",
              "6": capture.literal(revision.split("+")[0] if by_rule else revision),
              "7": capture.literal(by_rule), "8": capture.literal(""), "9": capture.literal({})}
    sql = POPULATION.read_text()
    if set(PLACES.findall(sql)) != set(values):
        raise Uncompared("mike's population query takes other values than this script gives it")
    return PLACES.sub(lambda place: values[place[1]], sql)


def decisions(head, since, until, author=None):
    sql = capture.bind((capture.QUERIES / "candidate_items.sql").read_text(), {"author": author})
    return capture.run("candidate_items", sql.replace(":population", population(head, since, until)))


def lets_through(model, answer, confidence):
    least = model["cutoffs"].get(answer, model["cutoffs"].get("*"))
    return least is not None and confidence > least


def live_answer(row):
    """What mike applied, or None when it applied nothing that is known."""
    return row["effective"] if row["status"] in ("delivered", "no_action") and row["effective"] in ANSWERS else None


def applied_alone(rows, model):
    """Refuses a question where mike applied something else than a live answer it was sure enough of."""
    for row in rows:
        applied = live_answer(row)
        if (applied and row["answer"] in ANSWERS and row["surely"] is not None and applied != row["answer"]
                and lets_through(model, row["answer"], row["surely"])):
            raise Uncompared("what mike applies here depends on more than this one answer")


def readable(row, model):
    """The same inputs mike's reader asks for: plain numbers, every required one, and at least one it knows."""
    features = row["features"]
    if not row["yes_no"] or not isinstance(features, dict):
        return False
    if any(name.startswith("opt/") or isinstance(value, bool) or not isinstance(value, (int, float))
           or not math.isfinite(value) for name, value in features.items()):
        return False
    return (all(one["name"] in features for one in model["inputs"] if one["always"])
            and any(one["name"] in features for one in model["inputs"]))


def chances(rows, head, tested):
    """The chance of yes for each row, from the offline scorer, once it has reproduced the saved test score."""
    try:
        from challengers import evaluate
        inputs = data.matrix([*rows, *tested], head["model"])
        return [float(one) for one in evaluate.baseline(head, inputs, data.labels(tested))[:len(rows)]]
    except ImportError as missing:
        raise Uncompared(f"scoring a saved model needs {missing.name}") from None
    except data.Unsupported as refused:
        raise Uncompared(str(refused)) from None


def judged(rows, head, tested):
    """The state of each decision that has no measured outcome."""
    model, waiting = head["model"], [row for row in rows if not row["measured"]]
    able = [row for row in waiting if readable(row, model)]
    yes = dict(zip((row["item_id"] for row in able), chances(able, head, tested)))
    return {row["item_id"]: state(yes.get(row["item_id"]), live_answer(row), model) for row in waiting}


def state(yes, live, model):
    if yes is None:
        return NO_INPUTS
    if live is None:
        return NO_LIVE_ANSWER
    answer, confidence = ("true", yes) if yes > 0.5 else ("false", 1 - yes)
    if confidence < model["decides_from"] or not lets_through(model, answer, confidence):
        return ABSTAINS
    return AGREES if answer == live else DIFFERS


def families(rows):
    """item -> family. Decisions that share a session line, a recorded group or a subject are one family."""
    parent = {}

    def root(name):
        while parent.setdefault(name, name) != name:
            name = parent[name]
        return name

    for row in rows:
        for key in row["group_keys"]:
            parent[root(key)] = root(f"item:{row['item_key']}")
    return {row["item_id"]: root(f"item:{row['item_key']}") for row in rows}


def may_hide_a_mistake(answer, policy):
    """An agreed answer can still be a mistake that the question's policy never allows."""
    return answer in policy.get("never_wrongly", ()) or any(one != answer for one in policy.get("critical", ()))


def differing(found):
    return {item for one in found for item, state in one["states"].items() if state == DIFFERS}


def line(one):
    """Counts only. It says how many decisions differ, never which way, because a reviewer may read it first."""
    head, states, rows = one["head"], one["states"], one["rows"]
    family, live = families(rows), {row["item_id"]: live_answer(row) for row in rows}

    def of(*wanted):
        return {family[item] for item, state in states.items() if state in wanted}

    settled = {family[item] for item, state in states.items()
               if state == AGREES and not may_hide_a_mistake(live[item], head["policy"])}
    count = collections.Counter(states.values())
    differ = [row for row in rows if states.get(row["item_id"]) == DIFFERS]
    yours = sum(row["in_your_project"] for row in differ)
    return {
        "point": head["point"], "variant": head["variant"], "axis": head["axis"], "run": head["run"],
        "artifact": head["artifact"], "since": one["since"].isoformat(), "until": one["until"].isoformat(),
        "live_answerer": head["today"]["answerer_revision"],
        "test_score_reproduced": {"right": head["expected_right"], "of": head["test"]},
        "eligible": len(rows), "measured": len(rows) - len(states), "unmeasured": len(states),
        **{name: count[name] for name in STATES},
        "families": {"unmeasured": len(of(*STATES)), "with_confident_agreement": len(of(AGREES)),
                     "agreement_cannot_hide_a_forbidden_mistake": len(settled), "with_a_difference": len(of(DIFFERS))},
        "projects_with_a_difference": len({row["project"] for row in differ}),
        "differs_in_your_project": yours if one["author"] else None,
        "review": review(head, yours or len(differ), days=one["days"], everywhere=not yours) if differ else None,
    }


def review(head, differ, days=DAYS, everywhere=False):
    """Suggest a sample of the differing decisions. A quarter of it is random, so a line does not say it differs.
    A session may look everywhere, but a note may only cite turns of its own project."""
    limit = next(size for size in range(differ, 4 * differ + 8) if size - max(1, size // 4) >= differ)
    limit = min(limit, 1000)
    return (f"scripts/decisions/observe sample {head['point']} --axis {head['axis']} --focus {REASON} "
            f"--days {days} --limit {limit} --per-session {limit} --seed 1{' --all-projects' if everywhere else ''}")
