"""The question as mike's local model is asked it (ours/prompt.rs and ours/fit.rs), for cases kept outside mike."""
import json, re
LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"; CUT = " […] "
CHARS = dict(session_judge=28_000, turn_judge=28_000, correction_classifier=28_000, leaf_judge=5_000, fleet_commit_message=3_000, lesson_supply=2_200)
def order(keys): return sorted(keys, key=lambda k: (len(k.encode()), k.encode()))
def stored(v):
    if isinstance(v, dict): return "{" + ", ".join(json.dumps(k, ensure_ascii=False) + ": " + stored(v[k]) for k in order(v)) + "}"
    if isinstance(v, list): return "[" + ", ".join(map(stored, v)) + "]"
    return json.dumps(v, ensure_ascii=False)
def middle_out(t, most):
    if len(t) <= most: return t
    keep = max(0, most - len(CUT)); head = keep // 2
    return t[:head] + CUT + t[len(t) - (keep - head):]
def longest(v): return len(v) if isinstance(v, str) else max(map(longest, v), default=0) if isinstance(v, list) else max(map(longest, v.values()), default=0) if isinstance(v, dict) else 0
def cut(v, most): return middle_out(v, most) if isinstance(v, str) else [cut(x, most) for x in v] if isinstance(v, list) else {k: cut(x, most) for k, x in v.items()} if isinstance(v, dict) else v
def within(v, chars):
    text, most = stored(v), longest(v)
    while len(text) > chars and most > 80:
        most = max(most * 4 // 5, 80); v = cut(v, most); text = stored(v)
    return middle_out(text, chars) if len(text) > chars else text
def words(v): return v if isinstance(v, str) else stored(v)
def axis_of(key): return re.sub(r"(^|_)\d+(?=_|$)", r"\1*", key)
def asked(point, state, q):
    c = q.get("criteria")
    if q["type"] == "noul": tail, keys = (f"yes: {words(c['true'])}\nno: {words(c['false'])}\n\nAnswer yes or no." if c else "\nAnswer yes or no."), None
    else:
        pairs = [(str(i), words(m)) for i, m in enumerate(c)] if q["type"] == "score" else [(k, words(c[k])) for k in order(c)][:52]
        each = 5_000 // max(1, len(pairs)); keys = [k for k, _ in pairs]
        tail = "Options:\n" + "\n".join(f"{l}. {k}: {middle_out(m, each)}" for l, (k, m) in zip(LETTERS, pairs)) + "\n\nAnswer with the letter of one option."
    return f"State:\n{within(state, CHARS.get(point, 8_000))}\n\nQuestion: {words(q['instructions'])}\n{tail}", keys
def answer(keys, said):
    said = str(said)
    if keys is None: return {"yes": "yes", "no": "no", "true": "yes", "false": "no", "True": "yes", "False": "no"}.get(said)
    return LETTERS[keys.index(said)] if said in keys else None
