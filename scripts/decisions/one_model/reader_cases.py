"""Everything the reader learns from, as the token numbers mike makes of it -> reader/data.jsonl and reader/about.json.
reader_cases.py <folder of the model> <mike> <tokenizer.json>

It reads what prepare.py read and wrote (examples.jsonl, labelled.jsonl, reserved.json, data/), and two files of its own:
  reader/calls.jsonl   past calls, from `mike decisions calls`
  reader/taught.jsonl  what the larger model was asked about past calls to teach: {"record": id, "asked": {"point/question": the question}, "answers": {"point/question": {answer: share}}}
The reader learns anew each night from the same practised weights, so only tonight's test has to stay unseen: no session and
no text of it is learned from. Only the larger model on this machine teaches, never another one that answered a call."""
import collections, concurrent.futures, hashlib, json, pathlib, random, re, subprocess, sys

import live_text as lt

TOKENS = 512
TEACHER = re.compile(r"^local/(mike-decisions-\d{8})$")
RENAMED = {  # what live questions call these facts now
    "correction_classifier": {"operator_message": "operator_next_message", "prior_turn_end": "assistant_turn_end"},
    "fleet_stop_check": {"open_questions_the_seat_asked": "open_questions_and_mail_the_seat_sent"},
}
CASES_OF_EACH, FEW, ENOUGH_CALLS, NEWEST = 30, 10, 50, 25
FREE = "any"  # stands for every question the reader has not learned; it is answered from its wording


def lines(path):
    if not path.exists(): return []
    with open(path) as file: return [json.loads(line) for line in file]
def axis_name(key): return re.sub(r"(^|_)C\d+(?=_|$)", r"\1C*", lt.axis_of(key))
def facts_of(user): return user.split("\n\nQuestion: ", 1)[0]
def without_numbers(text): return re.sub(r"[0-9a-f]{8}-[0-9a-f-]+|\d+", "#", text)


def offered(question):
    """The answers of a question as mike orders them, each with what it means."""
    means = question.get("criteria") or {}
    if question["type"] == "noul": return [("yes", means.get("true", "")), ("no", means.get("false", ""))]
    if question["type"] == "choice": return [(key, means[key]) for key in lt.order(means)]
    return [(str(level), words) for level, words in enumerate(means)]


def read_back(user):
    """The text the larger model learns from -> facts, what is asked, and the answers with what they mean."""
    facts, _, ask = user.partition("\n\nQuestion: ")
    try: facts = json.loads(facts.removeprefix("State:\n"))
    except ValueError: facts = facts.removeprefix("State:\n")
    if "\nOptions:\n" not in ask:
        ask, _, means = ask.rsplit("\n\nAnswer yes or no", 1)[0].partition("\nyes: ")
        yes, _, no = means.partition("\nno: ")
        return facts, ask, [("yes", yes), ("no", no)]
    ask, _, rest = ask.partition("\nOptions:\n"); options = []
    for line in rest.rsplit("\n\nAnswer with the letter", 1)[0].split("\n"):
        letter = lt.LETTERS[len(options)] if len(options) < len(lt.LETTERS) else None
        if letter and line.startswith(f"{letter}. "): key, _, means = line[3:].partition(": "); options.append([key, means])
        elif options: options[-1][1] += "\n" + line
    return facts, ask, [tuple(option) for option in options]


def said(answer, options): return answer if answer in ("yes", "no") else options[lt.LETTERS.index(answer)][0]


def today(point, facts):
    if not isinstance(facts, dict): return facts
    return {RENAMED.get(point, {}).get(key, key): value for key, value in facts.items() if key != "_learning"}


def known_cases(home):
    """What happened and what several models agree on, each text once. One that is answered in two ways counts for neither."""
    once = {}
    for line in lines(home / "examples.jsonl") + lines(home / "labelled.jsonl"):
        facts, ask, options = read_back(line["user"]); happened = "group_key" in line
        case = dict(point=line["point"], axis=axis_name(line["axis"]), facts=today(line["point"], facts), ask=ask, options=options, said=said(line["answer"], options),
                    source="outcome" if happened else "label", group=str(line["group_key"] if happened else line["group"]), item=line.get("item_key", ""), at=str(line.get("decided_at") or line.get("at", "")), text=facts_of(line["user"]))
        key = case["point"], case["axis"], json.dumps(case["facts"], sort_keys=True), ask, tuple(options); same = once.setdefault(key, case)
        if same["said"] != case["said"]: same["clash"] = True
    return [case for case in once.values() if not case.get("clash")]


def apart(home, cases):
    """-> the cases to learn from, and those of tonight's test: every session of which prepare.py keeps a case unseen."""
    reserved = set(map(str, json.loads((home / "reserved.json").read_text()))); unseen = {facts_of(line["messages"][1]["content"]) for name in ("test", "labelled") for line in lines(home / f"data/{name}.jsonl")}
    held = reserved | {str(line.get("group_key") or line["group"]) for line in lines(home / "examples.jsonl") + lines(home / "labelled.jsonl") if facts_of(line["user"]) in unseen}
    is_held = lambda case: case["group"] in held or "item:" + case["item"] in reserved
    test = [case for case in cases if is_held(case)]; texts = {case["text"] for case in test}
    return [case for case in cases if not is_held(case) and case["text"] not in texts], a_few_of_each(test), held


def a_few_of_each(test):
    """Up to 30 cases of a question, each answer in turn, the newest first. One message to several sessions counts once."""
    by, few = collections.defaultdict(list), []
    for case in sorted(test, key=lambda case: case["at"], reverse=True): by[case["source"], case["point"], case["axis"]].append(case)
    for _, same in sorted(by.items(), key=lambda of: of[0]):
        turns, ranked, messages = collections.Counter(), [], set()
        for case in same:
            if case["group"].startswith("said:") and case["group"] in messages: continue
            messages.add(case["group"]); ranked.append((turns[case["said"]], len(ranked), case)); turns[case["said"]] += 1
        few += [case for *_, case in sorted(ranked, key=lambda x: x[:2])[:CASES_OF_EACH]]
    return few


def shares_of(answer):
    if "noul" in answer: return {"yes": answer["noul"], "no": 1 - answer["noul"]}
    return answer.get("probabilities") or None


def lessons(home, calls, held):
    """What the larger model said of past calls: live, or asked again to teach, when it may have been asked other questions. None of a session the test holds."""
    names = sorted({found[1] for call in calls if (found := TEACHER.match(call.get("served_model") or ""))})[-2:]; taught = {line["record"]: line for line in lines(home / "reader/taught.jsonl")}; out = []
    for call in calls:
        session = str(call.get("session_id")); by = TEACHER.match(call.get("served_model") or ""); point = call["point"]
        if session in held or "session:" + session in held: continue
        live = by and by[1] in names and call["outcome"] == "ok"; asked = {f"{point}/{key}": question for key, question in call["questions"].items()} if live else {}; shares = {f"{point}/{key}": shares_of(answer) for key, answer in (call["answers"] or {}).items()} if live else {}
        if again := taught.get(call["id"]): asked |= again["asked"]; shares |= again["answers"]
        if not any(shares.values()): continue
        try: facts = today(point, json.loads(lt.within({k: v for k, v in call["state"].items() if k != "_learning"}, lt.CHARS.get(point, 8000))))
        except ValueError: continue
        for name, question in asked.items():
            of, _, key = name.partition("/")
            if shares.get(name) and question["type"] != "score": out.append(dict(point=of, axis=axis_name(key), facts=facts, ask=question["instructions"], options=offered(question), shares=shares[name], source="larger model", group=session))
    return out


def newest_versions(calls):
    """-> does this call ask the newest version of its question set?"""
    versions = {}
    def version(call): set_, _, number = call["question_set"].rpartition("_v"); return (call["point"], set_ or number), int(number) if set_ and number.isdigit() else 0
    for of, number in map(version, calls): versions[of] = max(number, versions.get(of, 0))
    return lambda call: version(call)[1] == versions[version(call)[0]]


def asked_now(calls):
    """How each question is worded in the newest calls, and the questions that each point asks now: those of the newest version of its question sets."""
    newest, wordings, asked, seen = newest_versions(calls), collections.defaultdict(dict), collections.defaultdict(set), collections.Counter()
    for call in sorted(filter(newest, calls), key=lambda call: call["id"], reverse=True):
        seen[call["point"]] += 1; seen[call["point"], call["question_set"]] += 1
        for key, question in call["questions"].items():
            name = f"{call['point']}/{axis_name(key)}"; asked[call["point"]].add(name)
            if seen[call["point"], call["question_set"]] <= NEWEST: wordings[name][without_numbers(question["instructions"]), json.dumps(offered(question))] = question
    return wordings, {point: names for point, names in asked.items() if seen[point] >= ENOUGH_CALLS}


def kinds_of_questions(cases, wordings):
    """dynamic: its answers differ from call to call. worded: it is asked in more ways than its numbers tell. rare: too few cases for answers of its own. same: another name for a question."""
    sets, words, many = collections.defaultdict(set), collections.defaultdict(set), collections.Counter()
    for case in cases: name = name_of(case); sets[name].add(tuple(key for key, _ in case["options"])); words[name].add(without_numbers(case["ask"])); many[name] += "at_test" not in case
    rare = {name for name in sets if many[name] < FEW}; dynamic = {name for name, of in sets.items() if len(of) > 2} - rare; worded = {name for name, of in words.items() if len(of) > 3} - dynamic - rare
    plain = [name for name in sorted(wordings) if name in sets and "*" not in name and name not in rare | dynamic | worded]; same = {}
    for name in plain:
        first = next((other for other in plain if other < name and other not in same and wordings[other].keys() & wordings[name].keys()), None)
        if first: same[name] = first
    answers = {name: sorted({key for keys in of for key in keys}, key=lambda key: (len(key.encode()), key)) for name, of in sets.items() if name not in rare | dynamic | same.keys()}
    return dict(rare=rare, dynamic=dynamic, worded=worded, same=same, answers=answers | {name: [] for name in dynamic})


def name_of(case): return f"{case['point']}/{case['axis']}"
def facts_alone(case): return case["point"] + json.dumps(case["facts"], sort_keys=True)


def options_in_the_facts(cases, dynamic):
    """For each point with a question whose answers stand in the facts: in which list they stand, so that a question beside it is asked with the same marks in the text."""
    places, always = collections.defaultdict(collections.Counter), collections.defaultdict(collections.Counter)
    for case in cases:
        if name_of(case) not in dynamic or "*" in case["axis"] or not isinstance(case["facts"], dict): continue
        keys = {key for key, _ in case["options"]}; inside = set()
        for top, value in case["facts"].items():
            for element in value if isinstance(value, list) else []:
                for field, text in element.items() if isinstance(element, dict) else [("", element)]:
                    if isinstance(text, str) and text in keys: places[case["point"]][top, field] += 1; inside.add(text)
        always[case["point"]].update((key, means) for key, means in case["options"] if key in ("none", "unknown", "new") and key not in inside)
    def beside(case):
        if case["point"] not in places or not isinstance(case["facts"], dict) or "*" in case["axis"]: return []
        top, field = places[case["point"]].most_common(1)[0][0]; value = case["facts"].get(top); found = [e.get(field) if isinstance(e, dict) else e for e in (value if isinstance(value, list) else [])]
        return [option for option, _ in always[case["point"]].most_common(1)] + [(text, "") for text in found if isinstance(text, str)]
    return beside


def texts(cases, kinds, rng):
    """Each case in the shapes it can be asked in: alone, beside other items of its call, and as a question the reader never learned."""
    beside = options_in_the_facts(cases, kinds["dynamic"])
    for number, case in enumerate(cases):
        name = name_of(case); base = dict(axis=case["axis"], state=case["facts"], instructions=case["ask"]); is_test = "at_test" in case; free = dict(base, options=case["options"], with_question=True, of=1 if is_test else rng.choice([1, 1, 2]))
        if name in kinds["rare"]: yield number, "learned" if is_test else FREE, FREE, free; continue
        own = dict(base, options=case["options"] if name in kinds["dynamic"] else beside(case), with_question=name in kinds["worded"])
        for of in [1] + ([rng.choice([2, 3]), 4] if "*" in case["axis"] and not is_test else []): yield number, "learned", kinds["same"].get(name, name), dict(own, of=of)
        yield number, FREE, FREE, free


def shaped(mike, tokenizer, asked, at_once=4):
    """mike's own rules turn each text into token numbers, the same that run live."""
    each = sorted(set(asked)); parts = [each[start::at_once] for start in range(at_once)]
    def one(part):
        done = subprocess.run([*mike, "decisions", "reader-texts", "--tokenizer", str(tokenizer), "--tokens", str(TOKENS)], input="\n".join(part), capture_output=True, text=True)
        if done.returncode: raise SystemExit("mike could not shape the texts: " + done.stderr[-500:])
        return zip(part, done.stdout.splitlines(), strict=True)
    with concurrent.futures.ThreadPoolExecutor(at_once) as pool: return {text: json.loads(line) for pairs in pool.map(one, filter(None, parts)) for text, line in pairs}


def write(home, mike, tokenizer):
    rng = random.Random(5); calls = lines(home / "reader/calls.jsonl"); wordings, asked = asked_now(calls)
    still_asked = lambda case: case["point"] not in asked or name_of(case) in asked[case["point"]]
    train, test, held = apart(home, known_cases(home)); test = [dict(case, at_test=at) for at, case in enumerate(test)]
    cases = [dict(case, split=split) for split, of in (("train", train), ("test", test), ("taught", lessons(home, calls, held))) for case in of if still_asked(case)]
    kinds = kinds_of_questions(cases, wordings); wanted = [(*rest, json.dumps(text, ensure_ascii=False)) for *rest, text in texts(cases, kinds, rng)]; read = shaped(mike, tokenizer, [text for *_, text in wanted])
    in_test, of_the_test, told = lambda number: cases[number]["split"] == "test", set(), collections.Counter()
    for number, _, _, text in wanted: of_the_test |= {json.dumps(read[text][:2]), facts_alone(cases[number])} if in_test(number) else set()
    known = {number for number, _, _, text in wanted if not in_test(number) and {json.dumps(read[text][:2]), facts_alone(cases[number])} & of_the_test}  # in every shape, not only the one that is the same
    with open(home / "reader/data.jsonl", "w") as out:
        for number, kind, question, text in wanted:
            case = cases[number]; shared, own, marks, marked = read[text]; differ = question == FREE or question in kinds["dynamic"]
            if number in known: told["left out, the test holds the text"] += 1; continue
            if differ and len(marks) != len(marked): told["left out, a mark was lost"] += 1; continue
            told[case["split"]] += 1
            out.write(json.dumps(dict(split=case["split"], n=number, at=case.get("at_test"), q=question, name=name_of(case), kind=kind, shared=shared, own=own, marks=marks if differ else [], keys=marked if differ else None,
                                      said=case.get("said"), shares=case.get("shares"), source=case["source"], group=case["group"])) + "\n")
    answers = kinds["answers"] | {FREE: []}
    about = dict(tokens=TOKENS, questions=sorted(kinds["answers"]) + [FREE], answers=answers, dynamic=sorted(kinds["dynamic"]) + [FREE], worded=sorted(kinds["worded"]), same=kinds["same"])
    (home / "reader/about.json").write_text(json.dumps(about)); return dict(told, questions=len(answers) - 1, answered_from_their_wording=sorted(kinds["rare"]))


if __name__ == "__main__": print(json.dumps(write(pathlib.Path(sys.argv[1]), [sys.argv[2]], pathlib.Path(sys.argv[3]))))
