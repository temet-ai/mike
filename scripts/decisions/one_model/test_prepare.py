import json, pathlib, subprocess, sys, tempfile, unittest

HERE = pathlib.Path(__file__).parent


def outcome(at, question="finished", answer="no"):
    return dict(id=at, point="thread_status", variant="v1", axis=question, item_key=f"item{at}", group_key=f"group{at}", writer="session",
                decided_at=f"2026-12-{1 + at // 1000:02}T{at % 1000 // 60:02}:{at % 60:02}:00Z", user=f"state {at}\n\nQuestion: is it {question}? Answer yes or no.", answer=answer)


class Prepare(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup); self.root = pathlib.Path(folder.name)
        self.lines("labelled.jsonl", []); (self.root / "reserved.json").write_text("[]")

    def lines(self, name, of): (self.root / name).write_text("".join(json.dumps(l) + "\n" for l in of))

    def part(self, name): return {int(json.loads(l)["messages"][1]["content"].split()[1]) for l in (self.root / "data" / f"{name}.jsonl").read_text().splitlines()}

    def split(self, outcomes, steps=40, **state):
        self.lines("examples.jsonl", outcomes)
        if state: (self.root / "split.json").write_text(json.dumps(dict(dict(test=[], apart=[], train=[l["group_key"] for l in outcomes], trained=[]), **state)))
        said = json.loads(subprocess.run([sys.executable, HERE / "prepare.py", self.root, "20", "20", str(steps)], capture_output=True, check=True, text=True).stdout)
        return said, self.part("train") | self.part("valid"), json.loads((self.root / "split.next.json").read_text())

    def test_first_time_trains_all_but_the_newest(self):
        said, chosen, state = self.split([outcome(at) for at in range(20)])
        self.assertEqual((said["test"], chosen, len(state["test"])), (3, set(range(17)), 3))

    def test_example_that_never_trained_is_new_whatever_its_id(self):
        said, chosen, _ = self.split([outcome(at) for at in range(20)], trained=list(range(5, 20)))
        self.assertEqual(said["new"], 5); self.assertLessEqual(set(range(5)), chosen)

    def test_newest_go_first_and_the_others_wait_for_the_next_night(self):
        said, chosen, _ = self.split([outcome(at) for at in range(50)], trained=[0])
        self.assertEqual((said["new"], chosen), (20, {0} | set(range(30, 50))))

    def test_a_quarter_of_a_night_is_left_for_what_trained_before(self):
        outcomes = [outcome(at, question) for question, first in (("finished", 0), ("parked", 100), ("waiting", 200)) for at in range(first, first + 20)]
        said, chosen, _ = self.split(outcomes, trained=list(range(200, 220)))
        self.assertEqual((said["new"], len(chosen), len(chosen & set(range(200, 220)))), (30, 40, 10))

    def test_only_what_trains_counts_as_trained(self):
        said, chosen, state = self.split([outcome(at, f"q{at // 20}") for at in range(200)], steps=160, trained=[0])
        checked = self.part("valid")
        self.assertEqual((said["valid"], len(state["trained"])), (80, 1 + said["train"] - (0 in chosen - checked))); self.assertFalse(checked & set(state["trained"]) - {0})


if __name__ == "__main__":
    unittest.main()
