"""The larger model answers past calls for the reader to learn from, where the reader is wrong most often and is asked most -> reader/taught.jsonl.
reader_teach.py <folder of the model> <login service of the larger model> [most calls 600] [most minutes 45]
One call at a time, and a pause as long as the call behind it, so that live calls get through. It goes on where it stopped."""
import collections, json, pathlib, plistlib, random, sys, time, urllib.request

import live_text as lt, reader_cases as rc

A_QUESTION_NOT_SCORED_IS_WRONG = 0.5
FAILURES_IN_A_ROW = 5
NEWEST = 100
AT_RANDOM = 5  # one in so many is drawn whatever the last scores say, so that a question that gets worse unseen is taught too


def address_of(service):
    """Where the larger model answers, from the service that runs it."""
    with open(service, "rb") as file: given = plistlib.load(file)["ProgramArguments"]
    after = lambda name: given[given.index(name) + 1]; return f"http://{after('--host')}:{after('--port')}/v1/systemone"


def how_wrong(home):
    """Of each question, the part of its cases the reader got wrong the last time."""
    cases, right = collections.Counter(), collections.Counter()
    for q in json.loads((home / "reader/questions.json").read_text()) if (home / "reader/questions.json").exists() else []: cases[q["question"]] += q["cases"]; right[q["question"]] += q["after"]
    return lambda name: 1 - right[name] / cases[name] if cases[name] else A_QUESTION_NOT_SCORED_IS_WRONG


def how_often(calls):
    """Of each point, the calls a day, from how quickly its newest ones came. The file holds only so many of each, so their number says nothing."""
    times = collections.defaultdict(list); [times[call["point"]].append(call["asked_at"]) for call in calls]; now = max(call["asked_at"] for call in calls); out = {}
    for point, at in times.items(): newest = sorted(at, reverse=True)[:NEWEST]; out[point] = len(newest) * 86400 / max(3600, now - newest[-1])
    return out


def chosen(calls, asked_before, wrong, most, rng):
    """Calls of today's questions that were not asked before, drawn by how often their questions are asked and how often the reader is wrong on them, and a part of them at random."""
    if not calls: return []
    newest, often = rc.newest_versions(calls), how_often(calls); names = lambda call: [f"{call['point']}/{rc.axis_name(key)}" for key in call["questions"]]
    held = collections.Counter(call["point"] for call in calls); need = lambda call: max(map(wrong, names(call)), default=0) * often[call["point"]] / held[call["point"]]
    may = [call for call in calls if newest(call) and call["id"] not in asked_before and call["questions"] and not rc.TEACHER.match(call.get("served_model") or "")]
    some = rng.sample(may, min(len(may), most // AT_RANDOM)); drawn = {call["id"] for call in some}; needed = [call for call in may if call["id"] not in drawn and need(call) > 0]
    out = some + sorted(needed, key=lambda call: rng.expovariate(need(call)))[:most - len(some)]; rng.shuffle(out); return out


def asked(address, call):
    """The facts go out as the text mike sends live, cut to the same length."""
    facts = lt.within({key: value for key, value in call["state"].items() if key != "_learning"}, lt.CHARS.get(call["point"], 8000)); body = json.dumps(dict(state=facts, questions=call["questions"])).encode(); request = urllib.request.Request(address, body, {"content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as reply: answers = json.load(reply)["answers"]
    name = lambda key: f"{call['point']}/{key}"
    return dict(record=call["id"], asked={name(key): question for key, question in call["questions"].items()}, answers={name(key): shares for key, answer in answers.items() if (shares := rc.shares_of(answer))})


def main(home, service, most=600, minutes=45):
    home = pathlib.Path(home); address, taught = address_of(service), home / "reader/taught.jsonl"; calls = rc.lines(home / "reader/calls.jsonl"); began, done, failed = time.time(), 0, 0
    with open(taught, "a") as out:
        for call in chosen(calls, {line["record"] for line in rc.lines(taught)}, how_wrong(home), int(most), random.Random(len(calls))):
            if time.time() - began > float(minutes) * 60 or failed == FAILURES_IN_A_ROW: break
            start = time.time()
            try: line = asked(address, call)
            except (OSError, ValueError, KeyError): failed += 1; time.sleep(1); continue
            out.write(json.dumps(line) + "\n"); out.flush(); done += 1; failed = 0; time.sleep(time.time() - start)
    print(f"{done} calls" + (", then it stopped answering" if failed == FAILURES_IN_A_ROW else ""))


if __name__ == "__main__": main(*sys.argv[1:])
