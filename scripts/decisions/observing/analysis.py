"""Every recorded observation with what mike knows about its item and turn, and counts by any dimension."""
import collections
import operator
import re

from . import capture, contract, seal, verdict

AT_ONCE = 500
NAMES = ("question", "point", "variant", "axis", "target", "basis", "use", "accepted", "collected", "fitted", "last_fit", "agrees_with_proof", "opened_by",
         "prompt_kind", "session", "author", "note", "item_id", "turn_id", "recorded_at", "decided_at")
DRAWN = tuple(f"draw.{name}" for name in seal.NAMES)
WHERE = re.compile(r"([A-Za-z][A-Za-z0-9_.-]*?)\s*(!=|>=|<=|=|>|<|~)(.*)", re.S)
ORDERED = {">": operator.gt, "<": operator.lt, ">=": operator.ge, "<=": operator.le}


class Unknown(Exception):
    pass


def known(name):
    if name not in NAMES and name not in DRAWN and not (name.startswith("fact.") and contract.FACT_KEY.fullmatch(name[5:])):
        raise Unknown(f"no dimension {name!r}. Use fact.<key>, or one of: {', '.join((*NAMES, *DRAWN))}")
    return name


def value_of(row, name):
    if name in DRAWN:
        return (row["draw"] or {}).get(name[5:])
    return row["facts"].get(name[5:]) if name.startswith("fact.") else row.get(name)


def shown(value):
    return {True: "true", False: "false", None: "null"}[value] if value is None or isinstance(value, bool) else str(value)


def condition(text):
    parts = WHERE.fullmatch(text)
    if not parts:
        raise Unknown(f"cannot read the condition {text!r}: write name=value, != > < >= <= or ~ for 'contains'")
    name, sign, wanted = known(parts[1]), parts[2], parts[3].strip()

    def holds(row):
        found = value_of(row, name)
        if sign == "=":
            return shown(found) == wanted
        if sign == "!=":
            return shown(found) != wanted
        if found is None:
            return False
        if sign == "~":
            return wanted.casefold() in shown(found).casefold()
        if isinstance(found, (int, float)) and not isinstance(found, bool):
            try:
                return ORDERED[sign](found, float(wanted))
            except ValueError:
                raise Unknown(f"{name} is a number, {wanted!r} is not") from None
        return ORDERED[sign](shown(found), wanted)
    return holds


def facts_of(observations):
    found = {}
    for start in range(0, len(observations), AT_ONCE):
        for row in capture.ask("facts", observations=observations[start:start + AT_ONCE]):
            found[row["n"]] = row
    return found


def asked_about(number, one, author):
    return {"n": number, "author": author, "item_id": one.get("item_id"), "turn_id": one["turn_id"]}


def rows(notes):
    """(rows, notes that break the contract)"""
    sound = [note for note in notes if not contract.note_faults(note["data"])]
    pairs = [(note, one) for note in sound for one in note["data"]["observations"]]
    facts = facts_of([asked_about(number, one, note["author"]) for number, (note, one) in enumerate(pairs)])
    accepted = accepted_in([note["note"] for note in sound])
    found = [row_of(note, one, facts[number], accepted)
             for number, (note, one) in enumerate(pairs)]
    mark_conflicts(found)
    return found, len(notes) - len(sound)


def agreed_on(observed):
    """The items whose valid observations all give one target. The rest are still open to look at."""
    return sorted(row["item_id"] for row in observed if len(row["targets"]) == 1)


def accepted_in(notes):
    """The (note, item) pairs mike's own view lets through, or None while this mike has no such view."""
    taken = capture.ask("accepted", notes=notes) if notes else []
    return {(row["note"], row["item_id"]): row for row in taken[1:]} if taken else None


def row_of(note, one, facts, accepted):
    use, why = verdict.judge(one, facts)
    proof = facts["settled_as"]
    attribution = (accepted or {}).get((note["note"], one.get("item_id")), {})
    return {
        "note": note["note"], "author": note["author"], "recorded_at": note["recorded_at"],
        "question": note["data"]["question"], "item_id": one.get("item_id"), "turn_id": one["turn_id"],
        "basis": one["basis"], "target": one["target"], "reason": one["reason"], "facts": one.get("facts", {}),
        "draw": seal.opened(one.get("facts", {}).get(seal.FACT), one.get("item_id")),
        "use": use, "why": why, "accepted": None if accepted is None else (note["note"], one.get("item_id")) in accepted,
        "collected": None if accepted is None else attribution.get("example") is not None,
        "fitted": None if accepted is None else attribution.get("last_fit") is not None,
        "last_fit": attribution.get("last_fit"),
        "agrees_with_proof": None if proof is None or one["target"] is None else proof == one["target"],
        **{name: facts[name] for name in ("point", "variant", "axis", "decided_at", "opened_by", "prompt_kind", "session")},
    }


def mark_conflicts(found):
    said = collections.defaultdict(set)
    for row in found:
        if row["use"] in (verdict.LABEL, verdict.COMPARISON):
            said[row["item_id"]].add(row["target"])
    for row in found:
        if len(said.get(row["item_id"], ())) > 1 and row["use"] in (verdict.LABEL, verdict.COMPARISON):
            row["use"], row["why"] = verdict.CONFLICTING, ["another note gives this decision a different target"]


def stats(found, by):
    groups = collections.defaultdict(list)
    for row in found:
        groups[tuple(shown(value_of(row, known(name))) for name in by)].append(row)
    lines = []
    for key, group in groups.items():
        agrees = collections.Counter(row["agrees_with_proof"] for row in group)
        lines.append({
            **dict(zip(by, key)), "observations": len(group),
            "items": len({row["item_id"] for row in group} - {None}), "turns": len({row["turn_id"] for row in group}),
            "sessions": len({row["session"] for row in group}),
            "targets": counts(row["target"] for row in group), "uses": counts(row["use"] for row in group),
            "proof": {"agrees": agrees[True], "disagrees": agrees[False]},
        })
    return sorted(lines, key=lambda line: (-line["observations"], [line[name] for name in by]))


def counts(values):
    return dict(collections.Counter(map(shown, values)).most_common())


def questions(found):
    groups = collections.defaultdict(list)
    for row in found:
        groups[row["question"]].append(row)
    return [{"question": question, "notes": len({row["note"] for row in group}), "observations": len(group),
             "points": counts(row["point"] for row in group), "uses": counts(row["use"] for row in group),
             "facts": fact_values(group)} for question, group in sorted(groups.items())]


def fact_values(group, most=8):
    values = collections.defaultdict(collections.Counter)
    for row in group:
        for key, value in row["facts"].items():
            if key == seal.FACT:
                continue
            values[key][shown(value)] += 1
    return {key: dict(found.most_common(most)) | ({"…": len(found) - most} if len(found) > most else {})
            for key, found in sorted(values.items())}
