"""Draws decisions for a session to review, and says how much of each question has been looked at.

The random part gives every open decision the same chance. The focus part looks for the cases that teach most.
Neither says which part or reason a line came from: that is sealed in facts.sample_draw.
"""
import collections
import concurrent.futures
import hashlib
import json

from . import candidates, capture, seal

VERSION = 1
KIND = "decision_sample"
TAG = "decision-sample"
CLOSE = 0.2
AT_ONCE = 1000
EVERY = 1_000_000
ALWAYS_OPEN = ("lesson_supply",)
AGAIN = ("abstained", "conflicting")
TURNS = (candidates.REASON, *(name for name in seal.REASONS if name != candidates.REASON))
LABELLED, ABSTAINED, CONFLICTING = "labelled", *AGAIN


def rank(seed, purpose, *what):
    return hashlib.sha256(json.dumps([seed, purpose, *what]).encode()).hexdigest()


def family(row):
    return row["point"], row["axis"]


def states(reviewed):
    return {int(row["item_id"]): LABELLED if len(row["targets"]) == 1 else CONFLICTING if row["targets"] else ABSTAINED
            for row in reviewed}


def asked_points(live):
    return sorted({row["point"] for row in live if row["with_a_session"]} | set(ALWAYS_OPEN))


def read(points, seed, axis=None, days=30, author=None, anywhere=False, unlinked=False, live=()):
    """(every citable open decision with its signals and review, the points that could not be read)"""
    def of(point):
        try:
            return point, capture.ask("queue", point=point, axis=axis, variant=None, days=days, session=None,
                                      author=author, observed=[], anywhere=anywhere, kept_back=False,
                                      unlinked=unlinked, seed=seed, per_session=EVERY, most=EVERY), None
        except capture.Unreadable as failed:
            return point, [], str(failed)

    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        answers = list(pool.map(of, points or asked_points(live)))
    rows = [row for _, found, _ in answers for row in found]
    reviews = states(capture.ask("reviewed"))
    return (joined(rows, reviews, signals([*(row["item_id"] for row in rows), *reviews], seed)),
            {point: fault for point, _, fault in answers if fault})


def signals(items, seed):
    wanted = sorted(set(items))
    return {row["item_id"]: row for start in range(0, len(wanted), AT_ONCE)
            for row in capture.ask("signals", items=wanted[start:start + AT_ONCE], seed=seed)}


def joined(rows, reviews, about):
    """One entry for each thing asked about: the same question about the same thing counts once, by its newest item."""
    things = by_thing(reviews, about)
    newest = {}
    for row in sorted(rows, key=lambda one: one["item_id"]):
        told = about.get(row["item_id"])
        if told and not told["is_blind_check"]:
            newest[told["same_as"]] = {"row": row, "told": told, "review": together(things.get(told["same_as"], ()))}
    return sorted(newest.values(), key=lambda one: one["row"]["item_id"])


def by_thing(reviews, about):
    found = collections.defaultdict(list)
    for item, state in reviews.items():
        if item in about:
            found[about[item]["same_as"]].append(state)
    return found


def together(found):
    settled = {state for state in found if state != ABSTAINED}
    return CONFLICTING if CONFLICTING in settled else LABELLED if settled else ABSTAINED if found else None


def is_unlinked(row):
    return all(cite["relation"] == "first_after_the_decision" for cite in row["cite"])


def marked(entries, differ):
    return [{**entry, "told": {**entry["told"], candidates.REASON: entry["row"]["item_id"] in differ}} for entry in entries]


def holds(entry, mixed=frozenset()):
    told = entry["told"]
    return {candidates.REASON: told.get(candidates.REASON, False),
            "answers_differ": told["answers_differ"], "call_failed": told["call_failed"],
            "close_call": told["margin"] is not None and told["margin"] < CLOSE,
            "answer_mix": told["was_answered"] and family(entry["row"]) in mixed, "few_examples": True}


def several_answers(entries):
    groups = collections.defaultdict(set)
    for entry in entries:
        if entry["told"]["was_answered"]:
            groups[family(entry["row"])].add(entry["told"]["answer_group"])
    return frozenset(name for name, found in groups.items() if len(found) > 1)


def draw(entries, examples, seed, limit, random, per_session, focus=seal.REASONS, again=()):
    """(the drawn entries, the random draws that already had a review, facts about the frame)"""
    asked = [entry for entry in entries if entry["told"]["asked_a_model"]]
    is_open = {id(entry): entry["review"] is None or entry["review"] in again for entry in asked}
    at_random, seen = [], []
    for entry in sorted(asked, key=lambda one: rank(seed, "random", one["row"]["item_id"])):
        if len(at_random) >= random:
            break
        (at_random if is_open[id(entry)] else seen).append(entry)
    chance = (len(at_random) + len(seen)) / len(asked) if asked else None
    mixed = several_answers(asked)
    taken = {id(entry) for entry in at_random}
    rest = [{**entry, "holds": holds(entry, mixed)} for entry in asked if is_open[id(entry)] and id(entry) not in taken]
    picked = pick(rest, examples, seed, limit - len(at_random), per_session, focus)
    drawn = [{**entry, "part": "random", "reason": None, "chance": chance, "holds": holds(entry, mixed)}
             for entry in at_random] + picked
    drawn.sort(key=lambda one: rank(seed, "order", one["row"]["item_id"]))
    frame = {"asked": len(asked), "open": sum(is_open.values()), "no_model_asked": len(entries) - len(asked),
             "random_chance": chance, "random_already_reviewed": len(seen),
             "candidates": {name: sum(holds(entry, mixed)[name] for entry in asked if is_open[id(entry)]) for name in focus}}
    return drawn, [{**entry, "part": "random", "reason": None, "chance": chance, "holds": holds(entry, mixed)}
                   for entry in seen], frame


def pick(entries, examples, seed, most, per_session, focus):
    """Goes round the reasons. Each time the question with the fewest picks gives one, the few_examples turn counts
    the training examples too, and the answer_mix turn takes the answer that question has given least so far."""
    left = {entry["row"]["item_id"]: entry for entry in entries}
    order = {item: rank(seed, "focus", item) for item in left}
    by_family, by_session, by_answer = collections.Counter(), collections.Counter(), collections.Counter()
    picked, reasons = [], [name for name in TURNS if name in focus]
    while reasons and len(picked) < most:
        for reason in list(reasons):
            able = [entry for entry in left.values()
                    if entry["holds"][reason] and by_session[entry["row"]["session"]] < per_session]
            if not able:
                reasons.remove(reason)
                continue
            if len(picked) >= most:
                break

            def wanted(entry):
                name = family(entry["row"])
                known = examples.get(name, 0) if reason == "few_examples" else 0
                group = (name, entry["told"]["answer_group"])
                return (known + by_family[name], rank(seed, reason, *name),
                        *((by_answer[group], rank(seed, reason, group[1])) if reason == "answer_mix" else ()),
                        order[entry["row"]["item_id"]])

            best = min(able, key=wanted)
            del left[best["row"]["item_id"]]
            by_family[family(best["row"])] += 1
            by_session[best["row"]["session"]] += 1
            by_answer[family(best["row"]), best["told"]["answer_group"]] += 1
            picked.append({**best, "part": "focus", "reason": reason, "chance": None})
    return picked


def named(seed, options, entries, drawn):
    """A changed focus or selection needs a new notebook entry even with the same seed."""
    frame = [[entry["row"]["item_id"], entry["review"], entry["told"].get(candidates.REASON, False)]
             for entry in entries]
    selected = [[entry["row"]["item_id"], entry["part"], entry["reason"]] for entry in drawn]
    return rank(seed, "sample", options, frame, selected)[:10]


def sealed(entry, sample):
    return seal.close(entry["row"]["item_id"], sample, entry["part"], entry["reason"], entry["chance"],
                      [name for name, found in entry["holds"].items() if found])


def shown(entry, sample):
    row = {name: value for name, value in entry["row"].items() if name != "waiting"}
    return {**row, "facts": {seal.FACT: sealed(entry, sample)}}


def note(sample, seed, options, frame, drawn, seen):
    data = {"version": VERSION, "sample": sample, "seed": seed, "options": options, "frame": frame,
            "draws": [{"item_id": entry["row"]["item_id"], "draw": sealed(entry, sample), "shown": was_shown}
                      for entries, was_shown in ((drawn, True), (seen, False)) for entry in entries]}
    return {"kind": KIND, "title": f"Decision sample {sample}", "status": "done", "tags": [TAG], "data": data}


def coverage(entries, live, examples):
    """One line a question: how much is there, how much a model was asked, and how much sessions have reviewed."""
    lines = {}
    for row in live:
        line = lines.setdefault((row["point"], row["axis"]), blank(row["point"], row["axis"]))
        line["live_in_all_projects"] += row["items"]
    for entry in entries:
        line = lines.setdefault(family(entry["row"]), blank(*family(entry["row"])))
        told = entry["told"]
        if not told["asked_a_model"]:
            line["no_model_asked"] += 1
            continue
        line["open_with_unlinked" if is_unlinked(entry["row"]) else "open_to_review"] += entry["review"] is None
        line["with_recorded_confidence"] += told["margin"] is not None
        for name in ("answers_differ", "close_call", "call_failed"):
            line[name] += holds(entry)[name]
        if entry["review"]:
            line[entry["review"]] += 1
    for name, line in lines.items():
        line["training_examples"] = examples.get(name, 0)
    return [lines[name] for name in sorted(lines, key=lambda one: (one[0], one[1] or ""))]


def blank(point, axis):
    return {"point": point, "axis": axis, **dict.fromkeys((
        "live_in_all_projects", "open_to_review", "open_with_unlinked", "no_model_asked", "with_recorded_confidence", "answers_differ",
        "close_call", "call_failed", LABELLED, ABSTAINED, CONFLICTING, "training_examples"), 0)}


def examples_of(rows):
    found = collections.Counter()
    for row in rows:
        found[row["point"], row["axis"]] += row["examples"]
    return found


def response(notes, things, about):
    """For each logged sample how many of its decisions got a review, by part and reason."""
    for held in notes:
        data = held["data"]
        groups = collections.defaultdict(collections.Counter)
        for one in data.get("draws", ()):
            told = seal.opened(one["draw"], one["item_id"])
            if told is None:
                groups["unreadable", None]["drawn"] += 1
                continue
            thing = about.get(one["item_id"], {}).get("same_as")
            group = groups[told["part"], told["reason"]]
            group["drawn"] += 1
            group[together(things.get(thing, ())) or "not_reviewed"] += 1
        yield {"sample": data["sample"], "note": held["note"], "author": held["author"], "drawn_at": held["drawn_at"],
               "seed": data["seed"], "options": data["options"], "frame": data["frame"],
               "parts": [{"part": part, "reason": reason, **count} for (part, reason), count
                         in sorted(groups.items(), key=lambda one: (one[0][0], one[0][1] or ""))]}
