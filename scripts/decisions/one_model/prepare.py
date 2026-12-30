"""What happened, and what several Claude models agree on -> train, valid, test and labelled.
prepare.py <folder> <most of one answer from outcomes> <from labels> [most steps when training again]
A session that was ever in the test stays there. Training again takes the examples that never trained, the newest first, and a sample of the others."""
import collections, hashlib, json, pathlib, random, sys
root = pathlib.Path(sys.argv[1]); HAPPENED, LABELLED = int(sys.argv[2]), int(sys.argv[3]); STEPS = int(sys.argv[4]) if len(sys.argv) > 4 else 2400
SYSTEM = "You answer one question about a recorded coding session. The state is JSON. Answer with one word, yes or no."
MOST_CHARS, TEST_SHARE = 6_500, 0.15
rank = {"operator": 0, "git": 1, "session": 2, "code": 3}
state_file = root/"split.json"; state = json.load(open(state_file)) if state_file.exists() else None
trained = set((state or {}).get("trained", [])); rng = random.Random(18 + len(trained))
held = set(json.load(open(root/"reserved.json"))); facts = lambda l: l["user"].split("\n\nQuestion: ", 1)[0]
examples = list(map(json.loads, open(root/"examples.jsonl"))); items = collections.defaultdict(list)
for l in examples: items[l["point"], l["variant"], l["axis"], l["item_key"]].append(l)
kept = []
for same in items.values():
    best = min(rank.get(l["writer"], 9) for l in same); said = {l["answer"] for l in same if rank.get(l["writer"], 9) == best}
    if len(said) == 1: kept.append(max((l for l in same if l["answer"] in said), key=lambda l: l["decided_at"]))
kept.sort(key=lambda l: l["decided_at"])
if state is None:
    by = collections.defaultdict(list)
    for l in kept: by[l["point"], l["axis"]].append(l)
    late = {g for g in held}
    for of in by.values():
        late |= {l["group_key"] for l in of[int(len(of) * (1 - TEST_SHARE)):]}
else:
    late, known = set(state["test"]) | held, set(state["train"])
    late |= {l["group_key"] for l in kept if l["group_key"] not in known and int(hashlib.sha256(l["group_key"].encode()).hexdigest(), 16) % 100 < TEST_SHARE * 100}
is_test = lambda l: l["group_key"] in late or "item:" + l["item_key"] in held
test = [l for l in kept if is_test(l)]; tested = {facts(l) for l in test}
labelled = [l for l in map(json.loads, open(root/"labelled.jsonl")) if facts(l) not in tested]
groups = sorted({l["group"] for l in labelled})
if state is None: rng.shuffle(groups); apart = set(groups[:len(groups) // 8])
else: apart = set(state["apart"])
def balanced(lines, most, newest=False):
    of = collections.defaultdict(list)
    for l in lines:
        if len(l["user"]) <= MOST_CHARS: of[l["point"], l["axis"], l["answer"]].append(l)
    return [l for same in of.values() for l in (same if len(same) <= most else same[-most:] if newest else rng.sample(same, most))]
may_train = [l for l in kept if not is_test(l)]; more = balanced([l for l in labelled if l["group"] not in apart], LABELLED)
fresh = balanced([l for l in may_train if l["id"] not in trained], HAPPENED, newest=True)
if state:
    fresh = rng.sample(fresh, min(len(fresh), STEPS * 3 // 4)); old = balanced([l for l in may_train if l["id"] in trained], HAPPENED) + more
    rng.shuffle(old); train = fresh + old[:STEPS - len(fresh)]
else: train = fresh + more
rng.shuffle(train); aside = 240 if len(train) > 1600 else 80
parts = dict(valid=train[:aside], train=train[aside:], test=test, labelled=[l for l in labelled if l["group"] in apart])
(root/"data").mkdir(exist_ok=True)
for name, of in parts.items():
    with open(root/"data"/f"{name}.jsonl", "w") as out:
        for l in of: out.write(json.dumps(dict(messages=[dict(role="system", content=SYSTEM), dict(role="user", content=l["user"]), dict(role="assistant", content=l["answer"])], point=l["point"], axis=l["axis"]), ensure_ascii=False) + "\n")
(root/"split.next.json").write_text(json.dumps(dict(trained=sorted(trained | {l["id"] for l in parts["train"] if "id" in l}), test=sorted(late), apart=sorted(apart), train=sorted({l["group_key"] for l in may_train} | set((state or {}).get("train", []))))))
print(json.dumps(dict(new=len(fresh) if state else len(train), outcomes=sum("id" in l for l in train), labels=sum("id" not in l for l in train), questions=len({(l["point"], l["axis"]) for l in train}), **{k: len(v) for k, v in parts.items()})))
