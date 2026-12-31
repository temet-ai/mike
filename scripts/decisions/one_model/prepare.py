"""What happened, and what several Claude models agree on -> train, valid, test and labelled.
prepare.py <folder> <most of one answer from outcomes> <from labels> [most steps when training again]
Training again takes the examples that never trained as they read now, the newest first, and a sample of the others, their options in a new order.
The test takes a few cases of each question from sessions that never trained. All others train, those of an earlier test too.
One message sent to several sessions counts once in it."""
import collections, hashlib, json, pathlib, random, sys
root = pathlib.Path(sys.argv[1]); HAPPENED, LABELLED = int(sys.argv[2]), int(sys.argv[3]); STEPS = int(sys.argv[4]) if len(sys.argv) > 4 else 2400
SYSTEM = "You answer one question about a recorded coding session. The state is JSON. Answer with one word, yes or no."
MOST_CHARS, TESTED, KEPT_OUT, CUT, LETTERS = 20_000, 20, 5, " […] ", "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
rank = {"operator": 0, "git": 1, "session": 2, "code": 3}
state_file = root/"split.json"; state = json.load(open(state_file)) if state_file.exists() else None
trained = dict((state or {}).get("trained", {})); rng = random.Random(18 + len(trained)); question = lambda l: (l["point"], l["axis"])
reads = lambda l: hashlib.sha256(l["user"].encode()).hexdigest()[:12]; case = lambda l: "/".join((l["point"], l["variant"], l["axis"], l["item_key"])); knows = lambda l: trained.get(case(l)) == reads(l)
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
    taught = set((state or {}).get("sessions", [])); seen = {facts(l) for l in labelled if l["group"] not in apart}
    taught |= {l["group_key"] for l in kept if facts(l) in seen}; tested = collections.Counter(question(l) for l in kept if is_reserved(l))
    for q, cases in sorted(of.items(), key=lambda x: (len(x[1]), x[0])):
        for l in each_answer([l for l in cases if l["group_key"] not in taught and not is_reserved(l)]):
            if tested[q] >= min(TESTED, len(cases) // KEPT_OUT): break
            group = l["group_key"]
            if group in out or any(tested[o] + n > len(of[o]) // KEPT_OUT for o, n in inside[group].items()): continue
            out.add(group); tested += inside[group]
    return out
late = chosen_for_the_test(); is_test = lambda l: l["group_key"] in late or is_reserved(l)
one_message = lambda l: (question(l), l["group_key"] if l["group_key"].startswith("said:") else l["id"])
test = list({one_message(l): l for l in kept if is_test(l)}.values()); tested = {facts(l) for l in test}; labelled = [l for l in labelled if facts(l) not in tested]
def balanced(lines, most, newest=False):
    of = collections.defaultdict(list)
    for l in lines: of[l["point"], l["axis"], l["answer"]].append(l)
    return [l for same in of.values() for l in (same if len(same) <= most else same[-most:] if newest else rng.sample(same, most))]
def to_train(l):
    """The live model reads up to 28,000 characters. A training step on that many takes 8.5 GB, so the middle of the state is cut out."""
    state, colon, asks = l["user"].partition("\n\nQuestion: "); most = MOST_CHARS - len(colon + asks) - len(CUT)
    return l if len(l["user"]) <= MOST_CHARS else dict(l, user=state[:most // 2] + CUT + state[-(most // 2):] + colon + asks)
cases, wrong = collections.Counter(), collections.Counter()
for q in json.load(open(root/"questions.json")) if (root/"questions.json").exists() else []: cases[q["question"]] += q["cases"]; wrong[q["question"]] += q["cases"] - q["after"]
def most_needed(lines, most):
    """More of the questions the last trained model got wrong, and of those with few cases. One it always had right still gets some, one never scored counts as half wrong."""
    few = collections.Counter(map(question, lines)); need = lambda l: (1 + wrong["/".join(question(l))]) / (2 + cases["/".join(question(l))]) / few[question(l)] ** 0.5
    return sorted(lines, key=lambda l: rng.random() ** (1 / need(l)), reverse=True)[:most]
def in_a_new_order(l):
    """A case that comes back has its options in another order, so that the model learns what they say and not where they stand."""
    asks, titled, options = l["user"].rpartition("\nOptions:\n"); options, ends, rest = options.rpartition("\n\nAnswer with the letter"); each = []
    if not titled or not ends or l["answer"] not in LETTERS: return l
    for line in options.split("\n"):
        if len(each) < len(LETTERS) and line.startswith(LETTERS[len(each)] + ". "): each.append(line[3:])
        elif each: each[-1] += "\n" + line
    at = LETTERS.index(l["answer"]); order = rng.sample(range(len(each)), len(each))
    if at >= len(each): return l
    return dict(l, user=asks + titled + "\n".join(f"{letter}. {each[o]}" for letter, o in zip(LETTERS, order)) + ends + rest, answer=LETTERS[order.index(at)])
may_train = [l for l in kept if not is_test(l)]; more = balanced([l for l in labelled if l["group"] not in apart], LABELLED)
fresh = balanced([l for l in may_train if not knows(l)], HAPPENED, newest=True)
if state:
    fresh = most_needed(fresh, STEPS * 3 // 4); old = balanced([l for l in may_train if knows(l)], HAPPENED) + more
    train = fresh + list(map(in_a_new_order, most_needed(old, STEPS - len(fresh))))
else: train = fresh + more
rng.shuffle(train); aside = 240 if len(train) > 1600 else 80
read = {case(l): reads(l) for l in may_train}; train = list(map(to_train, train)); parts = dict(valid=train[:aside], train=train[aside:], test=test, labelled=[l for l in labelled if l["group"] in apart])
(root/"data").mkdir(exist_ok=True)
for name, of in parts.items():
    with open(root/"data"/f"{name}.jsonl", "w") as out:
        for l in of: out.write(json.dumps(dict(messages=[dict(role="system", content=SYSTEM), dict(role="user", content=l["user"]), dict(role="assistant", content=l["answer"])], point=l["point"], axis=l["axis"]), ensure_ascii=False) + "\n")
learned = [l for l in parts["train"] if "id" in l]
(root/"split.next.json").write_text(json.dumps(dict(trained=trained | {case(l): read[case(l)] for l in learned}, sessions=sorted(set((state or {}).get("sessions", [])) | {l["group_key"] for l in learned}), apart=sorted(apart))))
print(json.dumps(dict(new=len(fresh) if state else len(train), outcomes=sum("id" in l for l in train), labels=sum("id" not in l for l in train), questions=len({question(l) for l in train}), **{k: len(v) for k, v in parts.items()})))
