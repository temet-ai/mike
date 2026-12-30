"""What happened, and what three Claude models agree on -> train, valid, test and test-labelled.
The test is never trained on: the newest work of each question, whole sessions at a time, and every reserved group."""
import collections, json, pathlib, random, sys
root = pathlib.Path(sys.argv[1]); held = set(json.load(open(root/"reserved.json")))
SYSTEM = "You answer one question about a recorded coding session. The state is JSON. Answer with one word, yes or no."
MOST_CHARS, TEST_SHARE = 6_500, 0.15
HAPPENED, LABELLED = int(sys.argv[2]), int(sys.argv[3])   # the most of one answer to one question
rank, rng = {"operator": 0, "git": 1, "session": 2, "code": 3}, random.Random(18)
facts = lambda l: l["user"].split("\n\nQuestion: ", 1)[0]
items = collections.defaultdict(list)
for l in map(json.loads, open(root/"examples.jsonl")): items[l["point"], l["variant"], l["axis"], l["item_key"]].append(l)
kept = []
for same in items.values():
    best = min(rank.get(l["writer"], 9) for l in same); said = {l["answer"] for l in same if rank.get(l["writer"], 9) == best}
    if len(said) == 1: kept.append(max((l for l in same if l["answer"] in said), key=lambda l: l["decided_at"]))
by = collections.defaultdict(list)
for l in kept: by[l["point"], l["axis"]].append(l)
late = {g for g in held}
for of in by.values():
    of.sort(key=lambda l: l["decided_at"]); late |= {l["group_key"] for l in of[int(len(of) * (1 - TEST_SHARE)):]}
is_test = lambda l: l["group_key"] in late or "item:" + l["item_key"] in held
test = [l for l in kept if is_test(l)]; tested = {facts(l) for l in test}
labelled = [l for l in map(json.loads, open(root/"labelled.jsonl")) if facts(l) not in tested]
groups = sorted({l["group"] for l in labelled}); rng.shuffle(groups); apart = set(groups[:len(groups) // 8])
def balanced(lines, most):
    of = collections.defaultdict(list)
    for l in lines:
        if len(l["user"]) <= MOST_CHARS: of[l["point"], l["axis"], l["answer"]].append(l)
    return [l for same in of.values() for l in (same if len(same) <= most else rng.sample(same, most))]
train = balanced([l for l in kept if not is_test(l)], HAPPENED); told = {facts(l) for l in train}
more = balanced([l for l in labelled if l["group"] not in apart], LABELLED)
train += more; rng.shuffle(train); parts = dict(valid=train[:80], train=train[80:], test=test, labelled=[l for l in labelled if l["group"] in apart])
(root/"data").mkdir(exist_ok=True)
for name, of in parts.items():
    with open(root/"data"/f"{name}.jsonl", "w") as out:
        for l in of: out.write(json.dumps(dict(messages=[dict(role="system", content=SYSTEM), dict(role="user", content=l["user"]), dict(role="assistant", content=l["answer"])], point=l["point"], axis=l["axis"]), ensure_ascii=False) + "\n")
print({k: len(v) for k, v in parts.items()}, "from labels", len(more), "questions", len({(l["point"], l["axis"]) for l in train}), "characters", sum(len(l["user"]) for l in train))
