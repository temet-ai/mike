import hashlib, json, pathlib, subprocess, sys, tempfile, unittest

HERE = pathlib.Path(__file__).parent


def outcome(at, question="finished", answer="no"):
    return dict(id=at, point="thread_status", variant="v1", axis=question, item_key=f"item{at}", group_key=f"group{at}", writer="session",
                decided_at=f"2026-12-{1 + at // 1000:02}T{at % 1000 // 60:02}:{at % 60:02}:00Z", user=f"state {at}\n\nQuestion: is it {question}? Answer yes or no.", answer=answer)


def case(l): return "/".join((l["point"], l["variant"], l["axis"], l["item_key"]))
def read(l): return hashlib.sha256(l["user"].encode()).hexdigest()[:12]


class Prepare(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); self.root = pathlib.Path(folder.name)
        self.lines("labelled.jsonl", []); (self.root / "reserved.json").write_text("[]")

    def lines(self, name, of): (self.root / name).write_text("".join(json.dumps(l) + "\n" for l in of))

    def part(self, name): return {int(json.loads(l)["messages"][1]["content"].split()[1]) for l in (self.root / "data" / f"{name}.jsonl").read_text().splitlines()}

    def split(self, outcomes, steps=40, trained=None, **state):
        self.lines("examples.jsonl", outcomes); taught = [l for l in outcomes if l["id"] in (trained or [])]
        if trained is not None: (self.root / "split.json").write_text(json.dumps(dict(apart=[], trained={case(l): read(l) for l in taught}, sessions=[l["group_key"] for l in taught]) | state))
        said = json.loads(subprocess.run([sys.executable, HERE / "prepare.py", self.root, "20", "20", str(steps)], capture_output=True, check=True, text=True).stdout)
        return said, self.part("train") | self.part("valid"), json.loads((self.root / "split.next.json").read_text())

    def test_first_time_trains_all_but_a_fifth_the_newest_of_each_answer(self):
        said, chosen, _ = self.split([outcome(at, answer="yes" if at < 5 else "no") for at in range(20)])
        self.assertEqual((said["test"], chosen), (4, set(range(18)) - {3, 4})); self.assertEqual(self.part("test"), {3, 4, 18, 19})

    def test_a_case_held_back_for_an_earlier_test_trains(self):
        said, chosen, state = self.split([outcome(at) for at in range(40)], trained=[0], test=[f"group{at}" for at in range(10, 40)])
        self.assertEqual((self.part("test"), said["test"]), (set(range(32, 40)), 8)); self.assertLessEqual(set(range(12, 32)), chosen); self.assertNotIn("test", state)

    def test_no_more_than_twenty_cases_of_a_question_are_held_back(self):
        self.assertEqual(self.split([outcome(at) for at in range(500)])[0]["test"], 20)

    def test_a_session_that_trained_is_never_tested(self):
        outcomes = [dict(outcome(at), group_key=f"group{at // 2}") for at in range(20)]
        self.split(outcomes, trained=[19, 17]); self.assertEqual(self.part("test"), {12, 13, 14, 15})

    def test_one_message_sent_to_several_sessions_is_tested_once(self):
        said, chosen, _ = self.split([dict(outcome(at), group_key="said:one" if at > 16 else f"group{at}") for at in range(20)])
        self.assertEqual(self.part("test"), {16, 19}); self.assertFalse(chosen & {17, 18})

    def test_a_reserved_session_never_trains(self):
        (self.root / "reserved.json").write_text(json.dumps([f"group{at}" for at in range(10)]))
        said, chosen, _ = self.split([outcome(at) for at in range(20)]); self.assertEqual((self.part("test"), chosen), (set(range(10)), set(range(10, 20))))

    def test_a_long_text_trains_without_its_middle(self):
        asks = "\n\nQuestion: is it finished? Answer yes or no."; long = dict(outcome(1), user="state 1 begins" + "a" * 28_000 + "ends" + asks)
        self.split([outcome(0), long, outcome(2)]); texts = [json.loads(l)["messages"][1]["content"] for name in ("train", "valid") for l in (self.root / "data" / f"{name}.jsonl").read_text().splitlines()]
        text = max(texts, key=len); self.assertTrue(19_990 <= len(text) <= 20_000 and text.startswith("state 1 begins") and text.endswith("ends" + asks) and " […] " in text)

    def test_example_that_never_trained_is_new_whatever_its_id(self):
        said, chosen, _ = self.split([outcome(at) for at in range(25)], trained=list(range(10, 25)))
        self.assertEqual(said["new"], 5); self.assertLessEqual(set(range(5)), chosen)

    def test_newest_go_first_and_the_others_wait_for_the_next_night(self):
        said, chosen, _ = self.split([outcome(at) for at in range(50)], trained=[0])
        self.assertEqual((said["new"], chosen), (20, {0} | set(range(20, 40)))); self.assertEqual(self.part("test"), set(range(40, 50)))

    def test_a_quarter_of_a_night_is_left_for_what_trained_before(self):
        outcomes = [outcome(at, question) for question, first in (("finished", 0), ("parked", 100), ("waiting", 200)) for at in range(first, first + 20)]
        said, chosen, _ = self.split(outcomes, trained=list(range(200, 220)))
        self.assertEqual((said["new"], len(chosen), len(chosen & set(range(200, 220)))), (30, 40, 10))

    def test_a_question_the_last_model_got_wrong_trains_more(self):
        (self.root / "questions.json").write_text(json.dumps([dict(set="test", question=f"thread_status/{q}", cases=20, always_the_same=10, before=0, after=right) for q, right in (("finished", 20), ("parked", 2))]))
        outcomes = [outcome(at, question, answer) for question, first in (("finished", 0), ("parked", 100)) for answer, start in (("yes", first), ("no", first + 50)) for at in range(start, start + 20)]
        _, chosen, _ = self.split(outcomes, trained=[l["id"] for l in outcomes]); self.assertGreater(len({at for at in chosen if at >= 100}), 25); self.assertTrue({at for at in chosen if at < 100})

    def test_only_what_trains_counts_as_trained(self):
        said, chosen, state = self.split([outcome(at, f"q{at // 20}") for at in range(200)], steps=160, trained=[0])
        checked = self.part("valid")
        self.assertEqual((said["valid"], len(state["trained"])), (80, 1 + said["train"] - (0 in chosen - checked))); self.assertFalse({f"group{at}" for at in checked - {0}} & set(state["sessions"])); self.assertEqual(len(state["sessions"]), len(state["trained"]))

    def test_a_case_that_reads_differently_now_trains_as_new_and_one_with_only_a_new_id_does_not(self):
        outcomes = [outcome(at) for at in range(20)]; self.split(outcomes, trained=range(5, 20))
        outcomes[18]["id"] = 99; outcomes[19].update(id=100, user=outcomes[19]["user"].replace("state 19", "state 19 as it is asked"))
        said, chosen, _ = self.split(outcomes, steps=80); self.assertEqual((said["new"], self.part("test")), (2, {1, 2, 3, 4})); self.assertIn(19, chosen)

    def test_a_case_that_comes_back_has_its_options_in_another_order_and_the_same_answer(self):
        def pick(at): return dict(outcome(at, answer="C"), user=f"state {at}\n\nQuestion: which?\nOptions:\nA. new: none\nB. one: such as\n  this\nC. right: it\nD. last: no\n\nAnswer with the letter of one option.")
        self.split([pick(at) for at in range(40)], trained=list(range(20))); orders = set()
        for l in (json.loads(l)["messages"] for name in ("train", "valid") for l in (self.root / "data" / f"{name}.jsonl").read_text().splitlines()):
            text, at = l[1]["content"], int(l[1]["content"].split()[1]); options = text.split("Options:\n")[1].split("\n\nAnswer")[0]
            self.assertIn(f"{l[2]['content']}. right: it", options); self.assertIn(". one: such as\n  this", options); self.assertTrue(text.endswith("\n\nAnswer with the letter of one option."))
            if at < 20: orders.add(options)
            else: self.assertEqual(l[2]["content"], "C")
        self.assertGreater(len(orders), 3)


if __name__ == "__main__":
    unittest.main()
