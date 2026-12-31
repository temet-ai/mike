import json, pathlib, sys, tempfile, unittest

import reader_cases

# Stands in for `mike decisions reader-texts`: a text becomes its length and its bytes, each offered answer gets a mark.
MIKE = '''
import json, sys
for line in sys.stdin:
    x = json.loads(line); own = list(json.dumps([x["state"], x["instructions"] if x["with_question"] else x["axis"]]).encode()); keys = [k for k, _ in x["options"]]
    print(json.dumps([[7] * (x["of"] > 1), own + [1] * len(keys), list(range(len(own), len(own) + len(keys))), keys]))
'''

YES_OR_NO = dict(type="noul", instructions="Is it so?", criteria={"true": "It is.", "false": "It is not."})


def user(facts, ask, options=None):
    tail = "\nyes: It is.\nno: It is not.\n\nAnswer yes or no." if options is None else "\nOptions:\n" + "\n".join(f"{letter}. {key}: means {key}" for letter, key in zip("ABCDEF", options)) + "\n\nAnswer with the letter of one option."
    return f"State:\n{json.dumps(facts)}\n\nQuestion: {ask}{tail}"


def outcome(at, answer="no", axis="finished", point="thread_status", facts=None, **more):
    return dict(dict(id=at, point=point, variant="v1", axis=axis, item_key=f"item{at}", group_key=f"session:{at}", writer="session", decided_at=f"2026-12-01T00:{at:02}:00Z", user=user(facts or {"note": f"case {at}"}, f"Is it {axis}?"), answer=answer), **more)


def call(at, session, by="local/mike-decisions-20261230", noul=0.9, axis="finished", facts=None, version="thread_status_v2"):
    question = dict(type="noul", instructions=f"Is it {axis}?", criteria={"true": "It is.", "false": "It is not."})
    return dict(id=at, asked_at=1_798_000_000 + at * 60, point="thread_status", question_set=version, session_id=session, state=facts or {"note": f"call {at}"}, questions={axis: question}, answers={axis: {"noul": noul}}, outcome="ok", served_model=by)


class Cases(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); self.home = pathlib.Path(folder.name); (self.home / "data").mkdir(); (self.home / "reader").mkdir()
        self.put("reserved.json", []); self.put("tokenizer.json", {}); [self.put(name, [], True) for name in ("labelled.jsonl", "data/labelled.jsonl", "reader/calls.jsonl", "reader/taught.jsonl")]; (self.home / "mike.py").write_text(MIKE)

    def put(self, name, what, each=False): (self.home / name).write_text("".join(json.dumps(line) + "\n" for line in what) if each else json.dumps(what))

    def write(self, examples, tested=(), **more):
        self.put("examples.jsonl", examples, True); self.put("data/test.jsonl", [dict(messages=[{}, dict(content=line["user"])]) for line in examples if line["id"] in tested], True)
        for name, of in more.items(): self.put({"labelled": "labelled.jsonl", "calls": "reader/calls.jsonl", "taught": "reader/taught.jsonl"}[name], of, True)
        told = reader_cases.write(self.home, [sys.executable, str(self.home / "mike.py")], self.home / "tokenizer.json")
        rows = [json.loads(line) for line in (self.home / "reader/data.jsonl").read_text().splitlines()]; return told, rows, json.loads((self.home / "reader/about.json").read_text())

    def groups(self, rows, split): return {row["group"] for row in rows if row["split"] == split}

    def test_no_session_and_no_text_of_the_test_is_learned_from(self):
        examples = [outcome(at) for at in range(20)] + [outcome(30, facts={"note": "case 3"}, group_key="session:77"), outcome(31, group_key="session:4", facts={"note": "another of session 4"})]
        _, rows, _ = self.write(examples, tested={3, 4}, calls=[call(100, 4), call(101, 50), call(102, 51, facts={"note": "case 3"})])
        self.assertEqual(self.groups(rows, "test"), {"session:3", "session:4"}); self.assertEqual(self.groups(rows, "train"), {f"session:{at}" for at in range(20)} - {"session:3", "session:4"}); self.assertEqual(self.groups(rows, "taught"), {"50"})

    def test_only_the_two_newest_larger_models_of_this_machine_teach(self):
        by = {60: "local/mike-decisions-20261229", 61: "local/mike-decisions-20261230", 62: "local/mike-decisions-20261231", 63: "jev-1", 64: "local/reader-20261231", 65: None}
        _, rows, _ = self.write([outcome(at) for at in range(20)], calls=[call(100 + session, session, name) for session, name in by.items()])
        self.assertEqual(self.groups(rows, "taught"), {"61", "62"})

    def test_a_call_answered_again_to_teach_counts_whoever_answered_it_live(self):
        _, rows, _ = self.write([outcome(at) for at in range(20)], calls=[call(100, 60, "jev-1", noul=0.1)], taught=[dict(record=100, asked={"thread_status/finished": YES_OR_NO, "turn_judge/reaction": YES_OR_NO}, answers={"thread_status/finished": dict(yes=0.8, no=0.2), "turn_judge/reaction": dict(yes=0.3, no=0.7)})])
        self.assertEqual({row["name"]: row["shares"]["yes"] for row in rows if row["split"] == "taught"}, {"thread_status/finished": 0.8, "turn_judge/reaction": 0.3})

    def test_a_text_answered_in_two_ways_counts_for_neither(self):
        same = dict(facts={"note": "same"}); _, rows, _ = self.write([outcome(at) for at in range(20)] + [outcome(21, "yes", **same), outcome(22, "no", **same)])
        self.assertFalse({"session:21", "session:22"} & self.groups(rows, "train"))

    def test_a_question_that_is_no_longer_asked_is_left_out(self):
        examples = [outcome(at) for at in range(20)] + [outcome(20 + at, axis="parked") for at in range(20)]
        self.assertIn("thread_status/parked", self.write(examples)[2]["questions"]); older = [call(80 + at, 180 + at, axis="parked", version="thread_status_v1") for at in range(20)]
        self.assertNotIn("thread_status/parked", self.write(examples, calls=older + [call(100 + at, 200 + at) for at in range(50)])[2]["questions"])

    def test_answers_that_differ_from_call_to_call_are_marked_and_rare_questions_get_none_of_their_own(self):
        which = [outcome(at, "B", "which", "mail_reply_link", user=user({"messages": [f"m{at}", f"n{at}"]}, "Which one?", ["none", f"m{at}", f"n{at}"])) for at in range(12)]; rare = [outcome(40, axis="seldom")]
        _, rows, about = self.write(which + rare + [outcome(at) for at in range(20, 34)]); marked = [row for row in rows if row["q"] == "mail_reply_link/which"]
        self.assertEqual(about["dynamic"], ["mail_reply_link/which", "any"]); self.assertEqual((marked[0]["said"], marked[0]["keys"], len(marked[0]["marks"])), ("m0", ["none", "m0", "n0"], 3)); self.assertEqual(about["answers"]["thread_status/finished"], ["no", "yes"])
        self.assertNotIn("thread_status/seldom", about["questions"]); self.assertEqual({row["q"] for row in rows if row["name"] == "thread_status/seldom"}, {"any"})

    def test_facts_are_called_what_live_questions_call_them(self):
        old = {"operator_message": "no, the other one", "_learning": {"x": 1}}; _, rows, _ = self.write([outcome(at, axis="corrects_prior_turn", point="correction_classifier", facts=old | {"at": at}) for at in range(12)]); text = bytes(rows[0]["own"][:-2]).decode()
        self.assertIn("operator_next_message", text); self.assertNotIn("_learning", text)


if __name__ == "__main__": unittest.main()
