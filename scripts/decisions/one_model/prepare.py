"""What happened, and what several Claude models agree on -> train, valid, test and labelled.
prepare.py <folder> <most of one answer from outcomes> <from labels> [most steps when training again]
Training again takes the examples that never trained, the newest first, and a sample of the others.
The test takes a few cases of each question from sessions that never trained. All others train, those of an earlier test too."""
import collections, json, pathlib, random, sys
root = pathlib.Path(sys.argv[1]); HAPPENED, LABELLED = int(sys.argv[2]), int(sys.argv[3]); STEPS = int(sys.argv[4]) if len(sys.argv) > 4 else 2400
SYSTEM = "You answer one question about a recorded coding session. The state is JSON. Answer with one word, yes or no."
MOST_CHARS, TESTED, KEPT_OUT, CUT = 20_000, 20, 5, " […] "
rank = {"operator": 0, "git": 1, "session": 2, "code": 3}
state_file = root/"split.json"; state = json.load(open(state_file)) if state_file.exists() else None
trained = set((state or {}).get("trained", [])); rng = random.Random(18 + len(trained)); question = lambda l: (l["point"], l["axis"])
reserved = set(json.load(open(root/"reserved.json"))); facts = lambda l: l["user"].split("\n\nQuestion: ", 1)[0]
examples = list(map(json.loads, open(root/"examples.jsonl"))); items = collections.defaultdict(list)
for l in examples: items[l["point"], l["variant"], l["axis"], l["item_key"]].append(l)
kept = []
for same in items.values():
    best = min(rank.get(l["writer"], 9) for l in same); said = {l["answer"] for l in same if rank.get(l["writer"], 9) == best}
    if len(said) == 1: kept.append(max((l for l in same if l["answer"] in said), key=lambda l: l["decided_at"]))
kept.sort(key=lambda l: l["decided_at"])
labelled = list(map(json.loads, open(root/"labelled.jsonl"))); groups = sorted({l["group"] for l in labelled})
if state is None: rng.shuffle(groups); apart = set(groups[:len(groups) // 8])
else: apart = set(state["apart"])
is_reserved = lambda l: l["group_key"] in reserved or "item:" + l["item_key"] in reserved
def each_answer(of):
    turns = collections.Counter(); ranked = []
    for l in reversed(of): ranked.append((turns[l["answer"]], len(ranked), l)); turns[l["answer"]] += 1
    return [l for *_, l in sorted(ranked, key=lambda x: x[:2])]
def chosen_for_the_test():
    """Sessions that never trained: up to 20 cases of a question, each answer in turn, the newest first, and never over a fifth of its cases."""
    of, inside, out = collections.defaultdict(list), collections.defaultdict(collections.Counter), set()
    for l in kept: of[question(l)].append(l); inside[l["group_key"]][question(l)] += 1
    taught = {l["group_key"] for l in examples if l["id"] in trained}; seen = {facts(l) for l in labelled if l["group"] not in apart}
    taught |= {l["group_key"] for l in kept if facts(l) in seen}; tested = collections.Counter(question(l) for l in kept if is_reserved(l))
    for q, cases in sorted(of.items(), key=lambda x: (len(x[1]), x[0])):
        for l in each_answer([l for l in cases if l["group_key"] not in taught and not is_reserved(l)]):
            if tested[q] >= min(TESTED, len(cases) // KEPT_OUT): break
            group = l["group_key"]
            if group in out or any(tested[o] + n > len(of[o]) // KEPT_OUT for o, n in inside[group].items()): continue
            out.add(group); tested += inside[group]
    return out
late = chosen_for_the_test(); is_test = lambda l: l["group_key"] in late or is_reserved(l)
test = [l for l in kept if is_test(l)]; tested = {facts(l) for l in test}; labelled = [l for l in labelled if facts(l) not in tested]
def balanced(lines, most, newest=False):
    of = collections.defaultdict(list)
    for l in lines: of[l["point"], l["axis"], l["answer"]].append(l)
    return [l for same in of.values() for l in (same if len(same) <= most else same[-most:] if newest else rng.sample(same, most))]
def to_train(l):
    """The live model reads up to 28,000 characters. A training step on that many takes 8.5 GB, so the middle of the state is cut out."""
    state, colon, asks = l["user"].partition("\n\nQuestion: "); most = MOST_CHARS - len(colon + asks) - len(CUT)
    return l if len(l["user"]) <= MOST_CHARS else dict(l, user=state[:most // 2] + CUT + state[-(most // 2):] + colon + asks)
may_train = [l for l in kept if not is_test(l)]; more = balanced([l for l in labelled if l["group"] not in apart], LABELLED)
fresh = balanced([l for l in may_train if l["id"] not in trained], HAPPENED, newest=True)
if state:
    fresh = rng.sample(fresh, min(len(fresh), STEPS * 3 // 4)); old = balanced([l for l in may_train if l["id"] in trained], HAPPENED) + more
    rng.shuffle(old); train = fresh + old[:STEPS - len(fresh)]
else: train = fresh + more
rng.shuffle(train); aside = 240 if len(train) > 1600 else 80
train = list(map(to_train, train)); parts = dict(valid=train[:aside], train=train[aside:], test=test, labelled=[l for l in labelled if l["group"] in apart])
(root/"data").mkdir(exist_ok=True)
for name, of in parts.items():
    with open(root/"data"/f"{name}.jsonl", "w") as out:
        for l in of: out.write(json.dumps(dict(messages=[dict(role="system", content=SYSTEM), dict(role="user", content=l["user"]), dict(role="assistant", content=l["answer"])], point=l["point"], axis=l["axis"]), ensure_ascii=False) + "\n")
(root/"split.next.json").write_text(json.dumps(dict(trained=sorted(trained | {l["id"] for l in parts["train"] if "id" in l}), apart=sorted(apart))))
print(json.dumps(dict(new=len(fresh) if state else len(train), outcomes=sum("id" in l for l in train), labels=sum("id" not in l for l in train), questions=len({question(l) for l in train}), **{k: len(v) for k, v in parts.items()})))
