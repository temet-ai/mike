"""The shape of a decision_observations note, and what may not be written in one."""
import json
import math
import re

KIND = "decision_observations"
TAG = "decision-evidence"
VERSION = 1
MOST = 100
QUESTION_CHARS = 240
REASON_CHARS = 512
FACTS = 24
FACT_CHARS = 200
QUOTED_WORDS = 7
BASES = ("prompt", "closing")
LARGEST_ID = 2**63 - 1
LARGEST_NUMBER = 10**15
FIELDS = {"item_id", "turn_id", "basis", "target", "reason", "facts"}
NEEDED = {"turn_id", "basis", "target", "reason"}
FACT_KEY = re.compile(r"[A-Za-z][A-Za-z0-9_.-]{0,63}")
CONTROL = re.compile(r"[\x00-\x1f\x7f-\x9f\u2028\u2029\ud800-\udfff]")
PRIVATE = (
    ("an e-mail address", re.compile(r"[\w.+-]+@[\w-]+\.[\w.-]+")),
    ("a web address", re.compile(r"\b(?:https?|ssh|file)://|\bwww\.", re.I)),
    ("a path of a home or data folder", re.compile(r"(?:^|[\s\"'(`=])(?:~|/(?:home|Users|mnt|root|srv|var|etc|tmp))/")),
    ("a session or other UUID", re.compile(r"\b[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}\b", re.I)),
    ("a phone number", re.compile(r"(?<![\w.:-])\+?\d(?:[ ().-]?\d){9,14}(?![\w:-])")),
    ("an IP address", re.compile(r"\b\d{1,3}(?:\.\d{1,3}){3}\b")),
    ("a key or token", re.compile(r"\b(?:sk|pk|rk|ghp|gho|ghs|glpat|xox[abp])[-_][A-Za-z0-9_-]{8,}|\bAKIA[A-Z0-9]{12,}|\beyJ[\w-]{10,}")),
    ("an @name", re.compile(r"(?<!\w)@[A-Za-z]\w+")),
)


class Refused(Exception):
    """The input is not a note mike's collector would read. Holds one line for each fault."""

    def __init__(self, faults):
        self.faults = [faults] if isinstance(faults, str) else list(faults)
        super().__init__("; ".join(self.faults))


def once_each(pairs):
    found = {}
    for key, value in pairs:
        if key in found:
            raise Refused(f"the key {key!r} is given twice")
        found[key] = value
    return found


def no_such_number(name):
    raise Refused(f"{name} is not a JSON number")


def load(text):
    try:
        return json.loads(text, object_pairs_hook=once_each, parse_constant=no_such_number)
    except (ValueError, RecursionError) as error:
        raise Refused(f"not JSON: {error}") from None


def read(text, question=None):
    """One contract document, or one observation a line together with the question."""
    if not text.strip():
        raise Refused("the input is empty")
    try:
        whole = load(text)
    except Refused:
        lines = [line for line in text.splitlines() if line.strip()]
        if len(lines) < 2:
            raise
        whole = [load(line) for line in lines]
    if isinstance(whole, dict) and "observations" not in whole and "turn_id" in whole:
        whole = [whole]
    if isinstance(whole, list):
        if question is None:
            raise Refused("a list of observations needs --question")
        return {"version": VERSION, "question": question, "observations": whole}
    if isinstance(whole, dict) and question is not None and whole.get("question") != question:
        raise Refused("--question differs from the question in the file")
    return whole


def private_text(text):
    return [name for name, pattern in PRIVATE if pattern.search(text)]


def text_faults(name, value, longest):
    if not isinstance(value, str) or not value.strip():
        return [f"{name} must be text"]
    faults = [f"{name} holds {what}" for what in private_text(value)]
    if value != value.strip() or CONTROL.search(value):
        faults.append(f"{name} has spaces around it, a line break or a control character")
    if len(value) > longest:
        faults.append(f"{name} has {len(value)} characters, the most is {longest}")
    return faults


def is_id(value):
    return type(value) is int and 0 < value <= LARGEST_ID


def fact_faults(facts):
    if not isinstance(facts, dict):
        return ["facts must be an object"]
    faults = []
    if len(facts) > FACTS:
        faults.append(f"facts has {len(facts)} keys, the most is {FACTS}")
    for key, value in facts.items():
        if not FACT_KEY.fullmatch(key):
            faults.append(f"fact {key[:40]!r}: a key is a letter, then letters, digits, '_', '.' or '-', up to 64")
        elif isinstance(value, str):
            faults += text_faults(f"fact {key}", value, FACT_CHARS)
        elif type(value) not in (int, float, bool) or not math.isfinite(value) or abs(value) > LARGEST_NUMBER:
            faults.append(f"fact {key} must be text, a number up to 10^15, true or false")
    return faults


def observation_faults(one):
    if not isinstance(one, dict):
        return ["not an object"]
    faults = [f"unknown field {key!r}" for key in sorted(set(one) - FIELDS)]
    faults += [f"{key} is missing" for key in sorted(NEEDED - set(one))]
    if faults:
        return faults
    if "item_id" in one and not is_id(one["item_id"]):
        faults.append("item_id must be a decision item's number; leave it out when there is none")
    if not is_id(one["turn_id"]):
        faults.append("turn_id must be a turn's number")
    if one["basis"] not in BASES:
        faults.append("basis must be prompt or closing")
    if one["target"] is not None:
        faults += text_faults("target", one["target"], FACT_CHARS)
    faults += text_faults("reason", one["reason"], REASON_CHARS)
    return faults + fact_faults(one.get("facts", {}))


def note_faults(data, most=MOST):
    if not isinstance(data, dict):
        return ["the document must be an object"]
    faults = [f"unknown field {key!r}" for key in sorted(set(data) - {"version", "question", "observations"})]
    if type(data.get("version")) is not int or data["version"] != VERSION:
        faults.append(f"version must be {VERSION}")
    faults += text_faults("question", data.get("question"), QUESTION_CHARS)
    observations = data.get("observations")
    if not isinstance(observations, list) or not observations:
        return faults + ["observations must be a list with at least one observation"]
    if most is not None and len(observations) > most:
        faults.append(f"{len(observations)} observations, a note holds {most}")
    first = {}
    for number, one in enumerate(observations, 1):
        found = observation_faults(one)
        faults += [f"observation {number}: {fault}" for fault in found]
        if found:
            continue
        about = one.get("item_id", canonical(one))
        if about in first:
            faults.append(f"observation {number}: the same {'item' if 'item_id' in one else 'observation'} "
                          f"as observation {first[about]}")
        first.setdefault(about, number)
    return faults


def checked(data, most=MOST):
    faults = note_faults(data, most)
    if faults:
        raise Refused(faults)
    return data


def whole_numbers(value):
    """PostgreSQL gives 1e2 back as 100, so a whole float and its integer are the same fact."""
    if isinstance(value, float) and value.is_integer():
        return int(value)
    if isinstance(value, dict):
        return {key: whole_numbers(one) for key, one in value.items()}
    return [whole_numbers(one) for one in value] if isinstance(value, list) else value


def canonical(value):
    return json.dumps(whole_numbers(value), sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def words(text):
    return re.findall(r"[^\W_]+", text.casefold())


def runs(text, length=QUOTED_WORDS):
    found = words(text)
    return {tuple(found[at:at + length]) for at in range(len(found) - length + 1)}


def said_in_quotes(text):
    marked = re.findall(r"[\"“”«»`]([^\"“”«»`]+)[\"“”«»`]", text)
    return [found for found in map(words, marked) if len(found) >= 2]


def quotes(one, source_runs, source_words, offered=()):
    """The fields of an observation that repeat the words of the turn it cites. `offered` are mike's own answers."""
    joined = " " + " ".join(source_words) + " "
    fields = [("reason", one["reason"])]
    if one["target"] is not None and one["target"] not in offered:
        fields.append(("target", one["target"]))
    fields += [("a fact's name", key) for key in one.get("facts", {})]
    fields += [(f"fact {key}", value) for key, value in one.get("facts", {}).items() if isinstance(value, str)]
    return [name for name, text in fields
            if runs(text) & source_runs
            or any(" " + " ".join(marked) + " " in joined for marked in said_in_quotes(text))]


def title(question):
    short = question if len(question) <= 80 else question[:79].rstrip() + "…"
    return f"Observations: {short}"


def note(data):
    return {"kind": KIND, "title": title(data["question"]), "status": "done", "tags": [TAG], "data": data}
