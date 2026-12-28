import json
import os
import pathlib
import stat
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import test_observe
from observing import analysis, capture, contract, notebook, sampling, seal

OWN, OTHER = test_observe.OWN, test_observe.OTHER
FAMILIES = (("turn_judge", "reaction"), ("turn_judge", "delivery"), ("lesson_supply", "situation_*"))
QUIET = {"asked_a_model": True, "call_failed": False, "margin": 0.9, "answers_differ": False, "is_blind_check": False,
         "was_answered": True}


def row(item, point="turn_judge", axis="reaction", session=None):
    return {"item_id": item, "point": point, "axis": axis, "session": session or f"session-{item}", "waiting": 3,
            "targets": ["accepted", "corrected"], "cite": [{"turn_id": item, "relation": "recorded", "basis": ["prompt"]}]}


def entry(item, review=None, group="a", session=None, family=FAMILIES[0], **told):
    return {"row": row(item, *family, session), "review": review,
            "told": {**QUIET, "item_id": item, "same_as": item, "answer_group": group, **told}}


def drawn(entries, examples=None, seed=1, limit=10, random=0, per_session=100, focus=seal.REASONS, again=()):
    return sampling.draw(entries, examples or {}, seed, limit, random, per_session, focus, again)


def items(found):
    return [one["row"]["item_id"] for one in found]


class Seal(unittest.TestCase):
    def test_it_opens_for_its_own_decision_only(self):
        text = seal.close(7, "26b0d04dc9", "focus", "close_call", None, ["close_call", "few_examples"])
        told = seal.opened(text, 7)
        self.assertEqual((told["sample"], told["part"], told["reason"], told["chance"]),
                         ("26b0d04dc9", "focus", "close_call", None))
        self.assertEqual([name for name in seal.REASONS if told[name]], ["close_call", "few_examples"])
        for other in (seal.opened(text, 8), seal.opened(text[:-2] + "aa", 7), seal.opened("d", 7), seal.opened("d!", 7),
                      seal.opened("draft", 7), seal.opened(3, 7), seal.opened(text, None)):
            self.assertIsNone(other)

    def test_neither_its_words_nor_its_length_tell_the_reason(self):
        found = [seal.close(item, "26b0d04dc9", part, reason, chance, holds)
                 for item in range(1, 30) for part, reason, chance, holds in (
                     ("random", None, 0.25, ()), ("focus", "answers_differ", None, seal.REASONS))]
        self.assertEqual(len({len(text) for text in found}), 1)
        self.assertEqual(len(set(found)), len(found))
        self.assertFalse(any(name in text for text in found for name in (*seal.REASONS, *seal.PARTS)))

    def test_a_seal_from_before_a_reason_was_added_still_opens(self):
        self.assertEqual(seal.REASONS[:5], ("answers_differ", "close_call", "call_failed", "answer_mix", "few_examples"))
        told = seal.opened(seal.close(7, "26b0d04dc9", "focus", "few_examples", None, ["few_examples"]), 7)
        self.assertEqual((told["reason"], told["candidate_differs"]), ("few_examples", False))

    def test_an_older_reader_can_skip_a_draw_for_a_new_reason(self):
        text = seal.close(7, "26b0d04dc9", "focus", "candidate_differs")
        self.assertEqual(seal.opened(text, 7)["reason"], "candidate_differs")
        with patch.object(seal, "VERSION", 1), patch.object(seal, "REASONS", seal.REASONS[:5]):
            self.assertIsNone(seal.opened(text, 7))
            early = seal.close(7, "26b0d04dc9", "focus", "close_call")
        self.assertEqual(seal.opened(early, 7)["reason"], "close_call")

    def test_a_draw_with_an_unknown_reason_or_part_is_unreadable(self):
        with patch.object(seal, "REASONS", (*seal.REASONS, "new_reason")):
            reason = seal.close(7, "26b0d04dc9", "focus", "new_reason")
        with patch.object(seal, "PARTS", (*seal.PARTS, "new_part")):
            part = seal.close(7, "26b0d04dc9", "new_part")
        for text in (reason, part):
            self.assertIsNone(seal.opened(text, 7))

    def test_a_note_may_hold_it(self):
        for item in range(1, 200):
            text = seal.close(item, "26b0d04dc9", "random", None, 0.5)
            data = test_observe.document(test_observe.observation(item, facts={seal.FACT: text}))
            self.assertEqual(contract.note_faults(data), [])


class Draw(unittest.TestCase):
    def test_a_changed_candidate_draw_gets_its_own_notebook_entry(self):
        def sample(item):
            entries = sampling.marked([entry(1), entry(2)], {item})
            picked = drawn(entries, limit=1, focus=["candidate_differs"])[0]
            self.assertEqual(items(picked), [item])
            return sampling.named(1, {}, entries, picked)

        self.assertEqual(sample(1), sample(1))
        self.assertNotEqual(sample(1), sample(2))

    def test_the_same_seed_gives_the_same_draw_and_another_seed_another(self):
        entries = [entry(item, family=FAMILIES[item % 3]) for item in range(1, 60)]
        first, again, other = (items(drawn(order, seed=seed, random=4)[0]) for order, seed in (
            (entries, 1), (entries[::-1], 1), (entries, 2)))
        self.assertEqual(first, again)
        self.assertNotEqual(first, other)
        self.assertEqual(len(set(first)), 10)

    def test_the_random_part_gives_every_decision_the_same_chance(self):
        entries = [entry(item, answers_differ=item <= 5) for item in range(1, 21)]
        counts = dict.fromkeys(range(1, 21), 0)
        for seed in range(800):
            found, seen, frame = drawn(entries, seed=seed, limit=5, random=5)
            self.assertEqual((len(found), seen, frame["random_chance"]), (5, [], 0.25))
            for item in items(found):
                counts[item] += 1
        self.assertTrue(all(140 < count < 260 for count in counts.values()), counts)

    def test_random_draws_a_session_already_reviewed_stay_in_the_sample(self):
        entries = [entry(item, review="labelled" if item % 2 else None) for item in range(1, 41)]
        found, seen, frame = drawn(entries, limit=5, random=5)
        self.assertTrue(all(item % 2 == 0 for item in items(found)))
        self.assertTrue(seen and all(item % 2 for item in items(seen)))
        self.assertEqual(frame["random_chance"], (len(found) + len(seen)) / 40)
        self.assertEqual({one["chance"] for one in found + seen}, {frame["random_chance"]})

    def test_reviewed_decisions_return_only_when_asked_for(self):
        entries = [entry(1), entry(2, "labelled"), entry(3, "abstained"), entry(4, "conflicting")]
        for again, left in (((), {1}), (("abstained",), {1, 3}), (("conflicting",), {1, 4})):
            with self.subTest(again):
                self.assertEqual(set(items(drawn(entries, again=again)[0])), left)

    def test_only_questions_a_model_was_asked_are_drawn(self):
        found, _, frame = drawn([entry(1), entry(2, asked_a_model=False)], random=1)
        self.assertEqual((items(found), frame["asked"], frame["no_model_asked"]), ([1], 1, 1))

    def test_each_reason_picks_what_it_says(self):
        entries = [entry(1, answers_differ=True), entry(2, margin=0.05), entry(3, call_failed=True, margin=None),
                   *(entry(item) for item in range(4, 30))]
        entries = sampling.marked(entries, {4, 99})
        for reason, item in (("answers_differ", 1), ("close_call", 2), ("call_failed", 3), ("candidate_differs", 4)):
            with self.subTest(reason):
                found, _, frame = drawn(entries, focus=[reason])
                self.assertEqual((items(found), found[0]["reason"], frame["candidates"]), ([item], reason, {reason: 1}))

    def test_where_a_candidate_differs_comes_before_every_other_reason(self):
        entries = sampling.marked([entry(item, margin=0.01) for item in range(1, 40)], {30})
        found = drawn(entries, limit=1)[0]
        self.assertEqual((items(found), found[0]["reason"]), ([30], "candidate_differs"))

    def test_an_uncaptured_confidence_is_no_close_call(self):
        self.assertEqual(drawn([entry(1, margin=None)], focus=["close_call"])[0], [])

    def test_the_focus_spreads_over_questions_and_sessions(self):
        entries = [entry(item, margin=0.1, family=FAMILIES[0]) for item in range(1, 50)]
        entries += [entry(50, margin=0.1, family=FAMILIES[1]), entry(51, margin=0.1, family=FAMILIES[2])]
        self.assertLess({50, 51}, set(items(drawn(entries, limit=4, focus=["close_call"])[0])))
        crowded = [entry(item, session="one") for item in range(1, 20)] + [entry(20)]
        self.assertEqual(len(drawn(crowded, per_session=2)[0]), 3)

    def test_the_question_with_the_fewest_examples_goes_first(self):
        entries = [entry(item, family=FAMILIES[item % 2]) for item in range(1, 20)]
        found = drawn(entries, {FAMILIES[0]: 100, FAMILIES[1]: 2}, limit=5, focus=["few_examples"])[0]
        self.assertEqual({sampling.family(one["row"]) for one in found}, {FAMILIES[1]})

    def test_the_answer_mix_draws_each_recorded_answer_as_often(self):
        entries = [entry(item, group="rare" if item <= 5 else "usual") for item in range(1, 101)]
        firsts = []
        for seed in range(200):
            found = drawn(entries, seed=seed, limit=10, focus=["answer_mix"])[0]
            self.assertEqual(sum(item <= 5 for item in items(found)), 5)
            firsts.append(items(drawn(entries, seed=seed, limit=1, focus=["answer_mix"])[0])[0] <= 5)
        self.assertTrue(60 < sum(firsts) < 140, sum(firsts))
        self.assertEqual(drawn(entries[5:], focus=["answer_mix"])[0], [])

    def test_a_line_shows_neither_part_nor_reason_nor_the_frame(self):
        entries = [entry(item, answers_differ=item < 8, margin=0.01) for item in range(1, 30)]
        found, _, _ = drawn(entries, random=5)
        for one in found:
            line = sampling.shown(one, "26b0d04dc9")
            self.assertEqual(set(line), {"item_id", "point", "axis", "session", "targets", "cite", "facts"})
            self.assertEqual(list(line["facts"]), [seal.FACT])
            self.assertEqual(seal.opened(line["facts"][seal.FACT], line["item_id"])["reason"], one["reason"])
        self.assertNotEqual([one["part"] for one in found], sorted(one["part"] for one in found))


class Frame(unittest.TestCase):
    def test_one_thing_asked_twice_counts_once_and_any_review_of_it_counts(self):
        about = {item: {**QUIET, "item_id": item, "same_as": same, "answer_group": "a", "is_blind_check": item == 5}
                 for item, same in ((1, 1), (2, 1), (3, 3), (4, 3), (5, 5), (9, 3))}
        found = sampling.joined([row(item) for item in (2, 1, 3, 4, 5)], {9: "abstained"}, about)
        self.assertEqual([(one["row"]["item_id"], one["review"]) for one in found], [(2, None), (4, "abstained")])

    def test_reviews_add_up_to_one_state(self):
        self.assertEqual(sampling.states([{"item_id": 1, "targets": ["true"]}, {"item_id": 2, "targets": []},
                                          {"item_id": 3, "targets": ["false", "true"]}]),
                         {1: "labelled", 2: "abstained", 3: "conflicting"})
        for states, whole in (((), None), (("abstained",), "abstained"), (("abstained", "labelled"), "labelled"),
                              (("labelled", "conflicting"), "conflicting")):
            self.assertEqual(sampling.together(states), whole)

    def test_a_question_nobody_can_be_cited_for_is_still_counted(self):
        live = [{"point": "thread_pick", "axis": "thread", "items": 191}]
        loose = entry(2)
        loose["row"]["cite"][0]["relation"] = "first_after_the_decision"
        lines = sampling.coverage([entry(1, margin=0.1), loose, entry(3, "abstained", margin=None),
                                   entry(4, asked_a_model=False)], live, {FAMILIES[0]: 70})
        self.assertEqual([(line["point"], line["live_in_all_projects"], line["open_to_review"]) for line in lines],
                         [("thread_pick", 191, 0), ("turn_judge", 0, 1)])
        self.assertEqual({name: lines[1][name] for name in ("open_with_unlinked", "abstained", "close_call", "no_model_asked",
                                                            "with_recorded_confidence", "training_examples")},
                         {"open_with_unlinked": 1, "abstained": 1, "close_call": 1, "no_model_asked": 1,
                          "with_recorded_confidence": 2, "training_examples": 70})

    def test_the_signals_give_no_answer_away(self):
        sql = (capture.QUERIES / "signals.sql").read_text()
        last = sql[sql.rindex("SELECT to_jsonb(row)"):]
        self.assertRegex(last, r"md5\([^;]*c\.answer\)")
        self.assertNotRegex(last.replace("c.answer))", ""), r"\banswer\b|shares|probability")
        for name in ("reviewed", "examples", "samples"):
            self.assertNotRegex((capture.QUERIES / f"{name}.sql").read_text(), r"attempt|\banswer\b|probability")


class Strata(unittest.TestCase):
    def test_a_recorded_draw_can_be_counted_by_part_and_reason(self):
        def about(item, part, reason=None, holds=()):
            return test_observe.observation(item, facts={seal.FACT: seal.close(item, "26b0d04dc9", part, reason, None, holds)})

        kept = test_observe.stored(1, about(1, "focus", "close_call", ["close_call"]), about(2, "random", None, ["close_call"]),
                                   test_observe.observation(3))
        with patch.object(capture, "ask", test_observe.answers({})):
            found, _ = analysis.rows([kept])
        lines = analysis.stats(found, ["draw.part", "draw.reason"])
        self.assertEqual({(line["draw.part"], line["draw.reason"]) for line in lines},
                         {("focus", "close_call"), ("random", "null"), ("null", "null")})
        self.assertEqual([one["item_id"] for one in found if analysis.condition("draw.close_call=true")(one)], [1, 2])
        self.assertNotIn(seal.FACT, analysis.questions(found)[0]["facts"])
        with self.assertRaises(analysis.Unknown):
            analysis.known("draw.answer")


PSQL = '''#!/usr/bin/env python3
import json, os, pathlib, sys
sql = sys.stdin.read()
folder = pathlib.Path(os.environ["FAKE_FOLDER"])
known = json.loads((folder / "known").read_text())
marks = {"candidate_cohort": "Duplicate examples in saved manifest", "pick": "context_reader", "candidate_items": "surely",
         "candidate": "'in_use'", "signals": "answer_group",
         "reviewed": "said.item_id", "examples": "from_sessions", "samples": "decision-sample",
         "queue": "paired_question", "points": "with_a_session"}
if known.get("refuses") in marks and marks[known["refuses"]] in sql:
    sys.exit("ERROR:  canceling statement due to statement timeout")
name = next(name for name, mark in marks.items() if mark in sql)
if name == "queue" and known.get("fails"):
    sys.exit("ERROR:  canceling statement due to statement timeout")
print(*map(json.dumps, known.get(name, [])), sep="\\n")
'''


class WithDatabase(test_observe.WithMike):
    def setUp(self):
        super().setUp()
        self.folder = pathlib.Path(self.enterContext(tempfile.TemporaryDirectory()))
        psql = self.folder / "psql"
        psql.write_text(PSQL)
        psql.chmod(psql.stat().st_mode | stat.S_IXUSR)
        self.enterContext(patch.dict(os.environ, {"MIKE_OBSERVE_PSQL": str(psql), "FAKE_FOLDER": str(self.folder)}))
        self.known = {"points": [{"point": "turn_judge", "axis": "reaction", "items": 9, "with_a_session": 9}],
                      "queue": [row(item) for item in range(1, 9)],
                      "signals": [{**QUIET, "item_id": item, "same_as": item, "answer_group": "a"} for item in range(1, 9)],
                      "reviewed": [{"item_id": 8, "targets": []}],
                      "examples": [{"point": "turn_judge", "axis": "reaction", "examples": 4, "from_sessions": 1}]}
        self.put()

    def put(self, **changed):
        (self.folder / "known").write_text(json.dumps({**self.known, **changed}))

    def run_script(self, *arguments):
        done = subprocess.run([str(test_observe.SCRIPT), *arguments], text=True, capture_output=True, timeout=30)
        return done, [json.loads(line) for line in done.stdout.splitlines()]


class Command(WithDatabase):
    def test_a_sample_is_logged_once_and_repeats(self):
        done, first = self.run_script("sample", "turn_judge", "--limit", "4", "--random", "2")
        self.assertEqual((done.returncode, len(first)), (0, 5), done.stderr)
        self.assertEqual(self.run_script("sample", "turn_judge", "--limit", "4", "--random", "2")[1], first)
        self.assertEqual(len(self.mike.changes), 1)
        kept = self.mike.notes[0]
        self.assertEqual((kept["session"], kept["kind"], kept["tags"]), (OWN, "decision_sample", ["decision-sample"]))
        shown = [(one["item_id"], one["draw"]) for one in kept["data"]["draws"] if one["shown"]]
        self.assertEqual(shown, [(one["item_id"], one["facts"][seal.FACT]) for one in first[:-1]])
        self.assertEqual((first[-1]["logged_in"], first[-1]["sample"]), (kept["note_uuid"], kept["data"]["sample"]))
        self.assertNotIn(8, [item for item, _ in shown])
        opened = [seal.opened(draw, item) for item, draw in shown]
        self.assertEqual(sorted(one["part"] for one in opened), ["focus", "focus", "random", "random"])

    def test_a_sample_note_is_no_evidence(self):
        self.run_script("sample")
        self.assertNotIn(contract.TAG, self.mike.notes[0]["tags"])
        self.assertEqual(notebook.notes(OWN), [])

    def test_looking_only_writes_nothing(self):
        for arguments in (("sample", "--no-log"), ("audit",), ("sample", "--no-log", "--author", OTHER)):
            done, found = self.run_script(*arguments)
            self.assertEqual((done.returncode, self.mike.changes), (0, []), done.stderr)
            self.assertTrue(found)

    def test_a_draw_that_cannot_be_logged_shows_no_case(self):
        done, found = self.run_script("sample", "--author", OTHER)
        self.assertEqual((done.returncode, found), (1, []))
        self.assertIn("only in its own notebook", done.stderr)

    def test_an_unread_question_is_never_passed_over_in_silence(self):
        self.put(fails=True)
        for arguments in (("sample", "turn_judge", "--no-log"), ("audit",)):
            done, found = self.run_script(*arguments)
            self.assertEqual((done.returncode, found), (1, []))
            self.assertIn("turn_judge is left out", done.stderr)

    def test_the_outcome_of_a_sample_counts_what_nobody_reviewed(self):
        self.run_script("sample", "--limit", "4", "--random", "4")
        data = self.mike.notes[0]["data"]
        asked = [one["item_id"] for one in data["draws"] if one["shown"]]
        self.put(samples=[{"note": "n", "author": OWN, "drawn_at": "2026-12-27T10:00:00+00:00", "data": data}],
                 reviewed=[{"item_id": asked[0], "targets": ["accepted"]}, {"item_id": asked[1], "targets": []}])
        done, found = self.run_script("audit", "--sample", data["sample"])
        self.assertEqual(done.returncode, 0, done.stderr)
        part = found[0]["parts"][0]
        self.assertEqual((part["part"], part["labelled"], part["abstained"], part["drawn"]),
                         ("random", 1, 1, len(data["draws"])))
        self.assertEqual(part["not_reviewed"], len(data["draws"]) - 2)

    def test_wrong_use_is_named(self):
        self.assertEqual(self.run_script("sample", "--focus", "rare")[0].returncode, 2)
        self.assertEqual(self.run_script("sample", "--limit", "2", "--random", "3")[0].returncode, 1)
        done, _ = self.run_script("sample", "turn_juge", "--no-log")
        self.assertEqual(done.returncode, 2)
        self.assertIn("turn_juge", done.stderr)


if __name__ == "__main__":
    unittest.main()
