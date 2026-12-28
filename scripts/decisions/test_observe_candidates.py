import datetime
import importlib.util
import json
import math
import pathlib
import unittest
from unittest.mock import patch

import test_observe_sample
from observing import candidates, capture, contract, seal

HAS_NUMPY = importlib.util.find_spec("numpy") is not None
NOW = datetime.datetime(2026, 12, 28, 4, 0, tzinfo=datetime.timezone.utc)
MODEL = {"kind": "yes_no", "answers": ["false", "true"], "weights": [[2.0, 1.0]], "base": [-1.0], "temperature": 2.0,
         "decides_from": 0.6, "cutoffs": {"true": 0.7, "false": 0.3},
         "inputs": [{"name": "size", "always": True, "low": 0.0, "high": 4.0, "spread": 2.0},
                    {"name": "word", "always": False, "low": 0.0, "high": 1.0, "spread": 1.0}]}
TESTED = [{"features": {"size": 4.0, "word": 1.0}, "target": "true"}, {"features": {"size": 0.0}, "target": "true"},
          {"features": {"size": 1.0}, "target": "false"}]


def chance(features):
    size = min(max(features["size"], 0.0), 4.0) / 2.0
    return 1 / (1 + math.exp(-(2.0 * size + features.get("word", 0.0) - 1.0) / 2.0))


def expected():
    told = [(chance(one["features"]), one["target"] == "true") for one in TESTED]
    return (sum((yes > 0.5) == right for yes, right in told),
            sum(-math.log(yes if right else 1 - yes) for yes, right in told) / len(told))


def head(**changed):
    right, loss = expected()
    return {"run": 195, "point": "turn_judge", "variant": "v", "axis": "reaction", "artifact": 27, "model": MODEL,
            "fitted_at": "2026-12-27T22:41:01+00:00", "test_from": "2026-12-20T18:53:20.920844+00:00",
            "policy": {"never_wrongly": ["true"], "critical": [], "whole_call": False}, "test": len(TESTED),
            "expected_right": right, "expected_loss": loss, "manifest_digest": "examples", "model_digest": "model", "in_use": False,
            "today": {"answerer_revision": "local/reader+12ab", "by_rule": False}, **changed}


def proof(**changed):
    saved = head()
    start, calibration = "2026-12-01T00:00:00+00:00", "2026-12-10T00:00:00+00:00"
    windows = {"from": start, "calibration_from": calibration, "test_from": saved["test_from"], "to": saved["fitted_at"]}
    meta = {**saved, "run_id": saved["run"], "finished_at": saved["fitted_at"], "train": 1, "cal": 1,
            "windows": windows, **changed}
    rows = []
    for part, when, examples in (("train", start, TESTED[:1]), ("cal", calibration, TESTED[-1:]),
                                 ("test", saved["test_from"], TESTED)):
        for example in examples:
            n = len(rows) + 1
            rows.append({**example, "id": n, "part": part, "item_key": f"item{n}", "family": f"family{n}",
                         "group_key": f"group{n}", "source": "turn_receipts_v1", "approved": True,
                         "decided_at": when, "known_at": when})
    return [meta, *rows]


def decision(item, live="false", family=None, size=0.0, **changed):
    """With size 0 the model is sure of no, with 4 it is sure of yes, with 1 it is unsure."""
    return {"item_id": item, "item_key": f"turn:{item}", "yes_no": True, "group_keys": [f"session:{family or item}"],
            "measured": False, "answer": live, "effective": live, "status": "delivered", "surely": 0.9,
            "features": {"size": size}, "project": 1, "in_your_project": True, **changed}


def compared(rows, **changed):
    whole = head(**changed)
    yes = {row["item_id"]: chance(row["features"]) if candidates.readable(row, MODEL) else None for row in rows}
    states = {row["item_id"]: candidates.state(yes[row["item_id"]], candidates.live_answer(row), MODEL)
              for row in rows if not row["measured"]}
    return {"head": whole, "since": NOW, "until": NOW, "rows": rows, "states": states, "author": "a", "days": 7}


class State(unittest.TestCase):
    def test_only_a_sure_candidate_agrees_or_differs(self):
        for yes, live, wanted in ((0.9, "true", candidates.AGREES), (0.9, "false", candidates.DIFFERS),
                                  (0.1, "false", candidates.AGREES), (0.1, "true", candidates.DIFFERS),
                                  (0.55, "false", candidates.ABSTAINS), (0.45, "false", candidates.ABSTAINS),
                                  (None, "true", candidates.NO_INPUTS), (0.9, None, candidates.NO_LIVE_ANSWER)):
            with self.subTest(yes=yes, live=live):
                self.assertEqual(candidates.state(yes, live, MODEL), wanted)

    def test_the_limits_are_those_of_the_saved_model(self):
        self.assertEqual(candidates.state(0.4, "false", MODEL), candidates.AGREES)
        self.assertEqual(candidates.state(0.7, "true", MODEL), candidates.ABSTAINS)
        self.assertEqual(candidates.state(0.5, "false", {**MODEL, "decides_from": 0.5}), candidates.AGREES)
        self.assertEqual(candidates.state(0.99, "true", {**MODEL, "cutoffs": {"false": 0.3}}), candidates.ABSTAINS)
        self.assertEqual(candidates.state(0.99, "true", {**MODEL, "cutoffs": {"*": 0.0}}), candidates.AGREES)

    def test_the_live_answer_is_what_mike_applied(self):
        self.assertEqual(candidates.live_answer(decision(1, answer="true", effective="false")), "false")
        for changed in ({"status": "overridden"}, {"status": None}, {"status": "intended"}, {"effective": None},
                        {"effective": "accepted"}):
            with self.subTest(changed):
                self.assertIsNone(candidates.live_answer(decision(1, **changed)))

    def test_inputs_the_model_could_not_read_live_are_missing_here_too(self):
        self.assertTrue(candidates.readable(decision(1), MODEL))
        for changed in ({"features": None}, {"features": {}}, {"features": {"word": 1.0}}, {"yes_no": False},
                        {"features": {"size": "1"}}, {"features": {"size": True}}, {"features": {"size": 1, "opt/a/b": 1}}):
            with self.subTest(changed):
                self.assertFalse(candidates.readable(decision(1, **changed), MODEL))
        optional = {**MODEL, "inputs": [{**one, "always": False} for one in MODEL["inputs"]]}
        self.assertFalse(candidates.readable(decision(1, features={"other": 1.0}), optional))


class Line(unittest.TestCase):
    def test_every_unmeasured_decision_has_exactly_one_state(self):
        rows = [decision(1), decision(2, "true"), decision(3, size=1.0), decision(4, features=None),
                decision(5, status=None), decision(6, measured=True)]
        line = candidates.line(compared(rows))
        self.assertEqual({name: line[name] for name in candidates.STATES}, dict.fromkeys(candidates.STATES, 1))
        self.assertEqual((line["eligible"], line["measured"], line["unmeasured"]), (6, 1, 5))

    def test_families_count_once_and_an_abstention_helps_none(self):
        rows = [decision(1, family="a"), decision(2, family="a"), decision(3, family="b", size=1.0),
                decision(4, "true", family="c"), decision(5, family="d"),
                decision(6, family="e", group_keys=["session:e", "session:d"])]
        found = candidates.line(compared(rows))["families"]
        self.assertEqual((found["unmeasured"], found["with_confident_agreement"], found["with_a_difference"]), (4, 2, 1))
        self.assertEqual(candidates.line(compared([decision(1, size=1.0)]))["families"]["with_confident_agreement"], 0)

    def test_an_agreement_that_could_hide_a_forbidden_mistake_is_kept_apart(self):
        found = candidates.line(compared([decision(1), decision(2, "true", size=4.0)]))["families"]
        self.assertEqual((found["with_confident_agreement"], found["agreement_cannot_hide_a_forbidden_mistake"]), (2, 1))
        critical = {"critical": ["true"], "never_wrongly": []}
        self.assertTrue(candidates.may_hide_a_mistake("false", critical))
        self.assertFalse(candidates.may_hide_a_mistake("true", critical))

    def test_it_names_no_decision_and_does_not_say_which_way_a_candidate_differs(self):
        one_way = candidates.line(compared([decision(71234, "true"), decision(71235)]))
        other_way = candidates.line(compared([decision(71234, "false", size=4.0), decision(71235)]))
        self.assertEqual(one_way, other_way)
        self.assertNotIn("7123", json.dumps(one_way))
        self.assertNotIn("session:", json.dumps(one_way))

    def test_the_command_it_gives_covers_the_differences_and_keeps_a_random_part(self):
        for differ in range(1, 200):
            limit = int(candidates.review(head(), differ).split("--limit ")[1].split()[0])
            random = max(1, limit // 4)
            self.assertGreaterEqual(limit - random, differ)
            self.assertLessEqual(limit, 2 * differ + 2)
        self.assertIsNone(candidates.line(compared([decision(1)]))["review"])

    def test_it_says_when_the_differences_lie_in_projects_you_cannot_record_for(self):
        there = {"in_your_project": False, "project": 2}
        mixed = candidates.line(compared([decision(1, "true"), decision(2, "true", **there), decision(3, "true", **there)]))
        self.assertEqual((mixed["differs"], mixed["projects_with_a_difference"], mixed["differs_in_your_project"]), (3, 2, 1))
        self.assertNotIn("--all-projects", mixed["review"])
        elsewhere = candidates.line(compared([decision(1, "true", **there), decision(2)]))
        self.assertEqual((elsewhere["differs"], elsewhere["differs_in_your_project"]), (1, 0))
        self.assertTrue(elsewhere["review"].endswith("--all-projects"))
        self.assertIsNone(candidates.line({**compared([decision(1, "true")]), "author": None})["differs_in_your_project"])


class Refusals(unittest.TestCase):
    def test_a_run_that_is_no_candidate_any_more_is_refused(self):
        for changed, why in (({"in_use": True}, "already answers"), ({"policy": {"whole_call": True}}, "whole call"),
                             ({"today": None}, "no live answer")):
            with self.subTest(changed), patch.object(capture, "ask", lambda name, **values: [head(**changed)]):
                with self.assertRaisesRegex(candidates.Uncompared, why):
                    candidates.saved(195)
        with patch.object(capture, "ask", lambda name, **values: []), self.assertRaises(candidates.Uncompared):
            candidates.saved(195)

    def test_every_partition_must_still_stand_even_when_the_test_score_has_not_changed(self):
        no_train, no_cal, no_test, crossed = proof(), proof(), proof(), proof()
        del no_train[1]
        del no_cal[2]
        del no_test[3]
        crossed[1]["family"] = crossed[-1]["family"]
        for rows, why in ((no_train, "missing"), (no_cal, "missing"), (no_test, "missing"),
                          (crossed, "Related work"), ([{"run_id": 195, "error": "reserved"}], "withdrawn")):
            with self.subTest(why=why), patch.object(capture, "ask", return_value=[head()]), \
                    patch.object(capture, "run", return_value=rows), self.assertRaisesRegex(candidates.Uncompared, why):
                candidates.saved(195)

    def test_a_proof_from_another_run_or_revision_is_refused(self):
        for changed in ({"run_id": 196}, {"manifest_digest": "revised"}, {"model_digest": "revised"}, {"axis": "other"}):
            with self.subTest(changed), patch.object(capture, "ask", return_value=[head()]), \
                    patch.object(capture, "run", return_value=proof(**changed)), self.assertRaises(candidates.Uncompared):
                candidates.saved(195)

    def test_the_full_proof_is_read_once_and_supplies_the_test_rows(self):
        with patch.object(capture, "ask", return_value=[head()]), patch.object(capture, "run", return_value=proof()) as read:
            _, tested = candidates.saved(195)
        read.assert_called_once()
        self.assertIn("decisions.learning_example_stands", read.call_args.args[1])
        self.assertNotIn(":'run_id'", read.call_args.args[1])
        self.assertEqual([example["id"] for example in tested], [3, 4, 5])

    def test_a_question_whose_answers_are_applied_together_is_refused(self):
        candidates.applied_alone([decision(1), decision(2, answer="true", effective="false", surely=0.65)], MODEL)
        with self.assertRaisesRegex(candidates.Uncompared, "more than this one answer"):
            candidates.applied_alone([decision(1, answer="true", effective="false", surely=0.95)], MODEL)

    def test_one_failure_is_named_and_leaves_the_others(self):
        found = [{"run_id": run, "point": "p", "variant": "v", "axis": axis} for run, axis in ((1, "a"), (2, "b"))]

        def one(run, days, now, author):
            if run == 1:
                raise capture.Unreadable("too slow")
            return {"run": run}

        with patch.object(candidates, "runs", lambda points, axis: found), patch.object(candidates, "compared", one):
            self.assertEqual(candidates.compare(), ([{"run": 2}], {"p/v/a": "too slow"}))


class Population(unittest.TestCase):
    def test_mikes_own_query_gets_every_value_it_takes(self):
        sql = candidates.population(head(), NOW - datetime.timedelta(days=7), NOW)
        self.assertNotRegex(sql, r"\$\d")
        self.assertIn(capture.literal("local/reader+12ab"), sql)
        self.assertIn(f"{capture.literal(NOW.isoformat())}::timestamptz", sql)
        by_rule = candidates.population(head(today={"answerer_revision": "rule/default@1+9f", "by_rule": True}), NOW, NOW)
        self.assertIn(capture.literal("rule/default@1"), by_rule)

    def test_a_query_that_takes_other_values_is_refused(self):
        with patch.object(pathlib.Path, "read_text", lambda path: "SELECT $1, $10"):
            with self.assertRaises(candidates.Uncompared):
                candidates.population(head(), NOW, NOW)

    def test_the_window_never_reaches_back_before_the_test_week(self):
        asked = []
        with patch.object(candidates, "saved", lambda run: (head(), TESTED)), \
                patch.object(candidates, "decisions", lambda head, since, until, author: asked.append((since, until)) or []), \
                patch.object(candidates, "judged", lambda rows, head, tested: {}):
            candidates.compared(195, 7, NOW - datetime.timedelta(days=5))
            candidates.compared(195, 7, NOW)
        self.assertEqual(asked[0][0], datetime.datetime.fromisoformat(head()["test_from"]))
        self.assertEqual(asked[1][0], NOW - datetime.timedelta(days=7))


@unittest.skipUnless(HAS_NUMPY, "the offline scorer needs numpy")
class Scores(unittest.TestCase):
    def test_the_offline_scorer_gives_the_chance_of_the_saved_model(self):
        rows = [decision(1, size=0.0), decision(2, size=9.0), decision(3, features={"size": 1.0, "word": 0.5, "new": 7.0})]
        for found, row in zip(candidates.chances(rows, head(), TESTED), rows, strict=True):
            self.assertAlmostEqual(found, chance(row["features"]), places=12)

    def test_a_saved_score_that_does_not_come_back_is_refused(self):
        for changed in ({"expected_right": 0}, {"expected_loss": expected()[1] + 1e-6}):
            with self.subTest(changed), self.assertRaisesRegex(candidates.Uncompared, "did not reproduce"):
                candidates.chances([decision(1)], head(**changed), TESTED)

    def test_a_question_with_nothing_left_to_read_still_has_to_prove_its_score(self):
        self.assertEqual(candidates.judged([decision(1, features=None)], head(), TESTED), {1: candidates.NO_INPUTS})
        with self.assertRaises(candidates.Uncompared):
            candidates.judged([], head(expected_right=0), TESTED)


class Command(test_observe_sample.WithDatabase):
    """The commands against the stand-in database: decisions 1 to 7 are open, and the candidate differs on 2 and 5."""

    def setUp(self):
        super().setUp()
        self.known |= {"pick": [{"run_id": 195, "point": "turn_judge", "variant": "v", "axis": "reaction"}],
                       "candidate": [head()], "candidate_cohort": proof(),
                       "candidate_items": [decision(item, "true" if item in (2, 5) else "false") for item in range(1, 9)]}
        self.put()

    def test_the_counts_are_printed_and_nothing_is_written(self):
        done, found = self.run_script("candidates", "turn_judge")
        self.assertEqual((done.returncode, self.mike.changes), (0, []), done.stderr)
        self.assertEqual((found[0]["differs"], found[0]["confident_agreement"], found[0]["run"]), (2, 6, 195))
        self.assertEqual(found[0]["differs_in_your_project"], 2)
        self.assertEqual(found[-1], {"compared": 1, "not_compared": {}})
        self.assertEqual(self.run_script("candidates", "turn_juge")[0].returncode, 2)

    def test_the_suggested_sample_preserves_the_days_and_allows_more_than_three_from_one_session(self):
        self.put(candidate_items=[decision(item, "true", family="same") for item in range(1, 6)])
        done, found = self.run_script("candidates", "--days", "1")
        self.assertEqual(done.returncode, 0, done.stderr)
        command = found[0]["review"].split()
        self.assertEqual(command[command.index("--days") + 1], "1")
        limit = command[command.index("--limit") + 1]
        self.assertEqual(command[command.index("--per-session") + 1], limit)
        self.assertGreaterEqual(int(limit), 6)

    def test_its_command_draws_the_differing_decisions_without_saying_so(self):
        command = self.run_script("candidates")[1][0]["review"].split()
        self.assertEqual(command[0], "scripts/decisions/observe")
        done, found = self.run_script(*command[1:])
        self.assertEqual(done.returncode, 0, done.stderr)
        opened = {one["item_id"]: seal.opened(one["facts"][seal.FACT], one["item_id"]) for one in found[:-1]}
        self.assertLessEqual({2, 5}, set(opened))
        self.assertEqual({item for item, told in opened.items() if told["candidate_differs"]}, {2, 5})
        self.assertIn("random", {told["part"] for told in opened.values()})
        self.assertNotRegex(json.dumps(found[:-1]), "candidate|differ|effective|answer")
        kept = self.mike.notes[0]["data"]
        self.assertEqual(kept["options"]["candidate_runs"], [195])
        self.assertNotIn(contract.TAG, self.mike.notes[0]["tags"])

    def test_a_comparison_that_fails_leaves_the_other_reasons(self):
        for refuses in ("pick", "candidate", "candidate_cohort", "candidate_items"):
            with self.subTest(refuses):
                self.put(refuses=refuses)
                done, found = self.run_script("sample", "--limit", "4", "--no-log")
                self.assertEqual((done.returncode, found[-1]["drawn"]), (0, 4), done.stderr)
                self.assertIn("statement timeout", json.dumps(found[-1]["not_compared"]))
                done, found = self.run_script("sample", "--focus", "candidate_differs", "--no-log")
                self.assertEqual((done.returncode, found), (1, []))
                self.assertIn("no saved model could be compared", done.stderr)
                self.assertEqual(self.run_script("candidates")[0].returncode, 1)


if __name__ == "__main__":
    unittest.main()
