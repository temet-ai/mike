"""Runs whose labels come from several sources."""
import json
import unittest
from argparse import Namespace
from copy import deepcopy
from unittest.mock import patch

import cohort
import handoff
import reader
import replay
import verified
import worker
from cohort import Unavailable
from compare import experiment
from questions import OBSERVATION, RECEIPTS, accepts
from test_replay import instant, snapshot
from test_verified import HIDDEN, PrivateState, partial
from test_worker import job

DIRECT, READING, NOTE = "turn_outcomes_v1", "turn_outcomes_read_v1", "session_observation_v1"


def label(row, source):
    row.update(source=source, writer="session" if source == NOTE else "code")


def mixed(sources, evidence=None):
    """The usual run, with some labels from another source. Adds a third test case."""
    run, rows = evidence or snapshot()
    last = dict(deepcopy(rows[-1]), id=13, item_key="turn:13", group_key="session:13", family="session:13",
                decided_at=instant(12), known_at=instant(12), target="true")
    run["test_ids"].append(13)
    rows.append(last)
    for row in rows:
        if row["id"] in sources:
            label(row, sources[row["id"]])
    return run, rows


def cases(run, rows):
    examples, omissions = cohort.prepare(run, rows, "test", False)
    for example in examples:
        example.vector, example.tokens = [1.0, float(example.id % 3)], [1, example.id, 4, 3]
    return examples, omissions


class LabelSourceTest(unittest.TestCase):
    def test_every_source_of_a_turn_fact_may_train(self):
        run, rows = mixed({1: DIRECT, 2: READING, 3: NOTE})
        examples, omissions = cases(run, rows)
        self.assertEqual([e.id for e in examples], list(range(1, 14)))
        self.assertEqual(omissions["unusable_text"], {})
        self.assertEqual(cohort.support(examples)["train"]["sources"],
                         {"turn_receipts_v1": 5, DIRECT: 1, READING: 1, NOTE: 1})

    def test_a_reading_of_commands_is_never_calibrated_or_tested_on(self):
        examples, omissions = cases(*mixed({2: READING, 9: READING, 13: READING}))
        self.assertTrue({2} <= {e.id for e in examples})
        self.assertTrue({9, 13}.isdisjoint(e.id for e in examples))
        self.assertEqual({part: dict(n) for part, n in omissions["unusable_text_by_part"].items()},
                         {"train": {}, "calibration": {"training-only label outside training": 1},
                          "test": {"training-only label outside training": 1}})

    def test_a_session_note_outside_training_refuses_the_run(self):
        for example in (9, 13):
            with self.subTest(example=example), self.assertRaisesRegex(Unavailable, "only train"):
                cohort.validate(*mixed({example: NOTE}))

    def test_a_source_needs_its_own_writer_version_and_kind_of_question(self):
        for change in ({"writer": "operator"}, {"version": 2}, {"source": "turn_reply_words_v1"},
                       {"proof_valid": False}):
            run, rows = mixed({1: DIRECT})
            rows[0].update(change)
            with self.subTest(change=change), self.assertRaises(Unavailable):
                cohort.validate(run, rows)
        self.assertTrue(accepts(*OBSERVATION, RECEIPTS))
        self.assertFalse(accepts(*OBSERVATION, ("blind_check", "operator")))
        self.assertFalse(accepts(DIRECT, "code", ("lesson_applied", "session")))

    def test_other_labels_do_not_make_up_for_missing_test_groups(self):
        run, rows = mixed({12: DIRECT, 13: DIRECT})
        examples, _ = cases(run, rows)
        support = cohort.support(examples)
        self.assertEqual((support["test"]["rows"], support["test"]["groups"]), (1, 1))
        self.assertEqual(support["test_apart"], {DIRECT: {"groups": 2, "rows": 2, "classes": {"false": 1, "true": 1}}})
        self.assertEqual(list(cohort.requirements(examples, run["policy"])), ["Test needs 2 independent groups"])

    def test_an_answer_absent_from_training_is_found_in_either_test(self):
        run, rows = mixed({13: DIRECT})
        rows[-1]["target"] = "maybe"
        self.assertEqual(list(cohort.requirements(cases(run, rows)[0], run["policy"])),
                         ["test includes an answer absent from training"])

    def test_a_lost_example_is_named_by_source_and_reason(self):
        run, rows = mixed({})
        run["refused"] = [{"source": DIRECT, "reason": "reserved", "examples": 2}]
        with self.assertRaisesRegex(cohort.Refused, r"reserved in turn_outcomes_v1 \(2\)") as refusal:
            cohort.validate(run, rows[1:])
        self.assertNotIsInstance(refusal.exception, cohort.Partial)

    def test_a_handoff_with_a_training_only_label_is_refused(self):
        run, rows = mixed({13: READING})
        data = cohort.canonical({"rows": [{"example_id": 13, "probabilities": {"false": 0.5, "true": 0.5}}]})
        doc = {"handoff_digest": handoff.hashlib.sha256(data).hexdigest(), "vector_scope": "as_of",
               "classes": ["false", "true"], "variant": run["variant"]}
        with self.assertRaisesRegex(Unavailable, "Ineligible"):
            handoff.comparison(doc, data, cohort.validate(run, rows), run)


class ScoreTest(PrivateState):
    def test_each_kind_of_label_has_its_own_scores(self):
        import torch
        from transformers import Qwen3Config, Qwen3Model

        torch.manual_seed(12)
        Qwen3Model(Qwen3Config(vocab_size=64, hidden_size=16, intermediate_size=32, num_hidden_layers=1,
                               num_attention_heads=2, num_key_value_heads=1, head_dim=8,
                               use_cache=False)).save_pretrained(self.state)
        run, rows = mixed({13: DIRECT})
        rows[-1]["incumbent"] = "false"

        def fit(examples):
            predictions = {}
            return experiment(examples, reader.load_base(self.state), 5, 2, lambda: None,
                              candidate=predictions), predictions

        examples, _ = cases(run, rows)
        both, predictions = fit(examples)
        alone, _ = fit([e for e in examples if e.id != 13])
        apart = both.pop("test_apart")
        self.assertEqual(both, alone)
        self.assertEqual(both["scores"]["recorded"]["answered"], 0)
        self.assertEqual(list(apart), [DIRECT])
        self.assertEqual((apart[DIRECT]["rows"], apart[DIRECT]["groups"]), (1, 1))
        self.assertEqual(apart[DIRECT]["scores"]["recorded"], {"answered": 1, "missing": 0, "correct": 0, "accuracy": 0.0})
        self.assertEqual(apart[DIRECT]["comparisons"]["tuned_vs_recorded"]["pairs"], 1)
        self.assertEqual(set(predictions), {9, 10, 11, 12, 13})
        kept = verified.measurements(dict(both, test_apart=apart))["test_apart"][DIRECT]
        self.assertNotIn("recorded", kept["scores"])
        self.assertNotIn("tuned_vs_recorded", kept["comparisons"])


class BenchmarkSourceTest(PrivateState):
    def hide(self, *ids, reasons=("previous_turn_by_machine",)):
        run, rows = mixed({2: DIRECT, 3: READING, 4: NOTE, 13: DIRECT}, partial())
        run["left_out"] = [{**{k: v for k, v in row.items() if k not in HIDDEN}, "reasons": list(reasons)}
                           for row in rows if row["id"] in ids]
        return run, [row for row in rows if row["id"] not in ids]

    def test_omissions_are_counted_by_source_and_the_selection_freezes(self):
        run, rows = self.hide(2, 4, 13)
        self.assertEqual([row["id"] for row, _ in verified.check(run, rows)], [1, 3, *range(5, 13)])
        report = verified.summary(run)
        self.assertEqual(report["train"]["sources"], {DIRECT: 1, NOTE: 1})
        self.assertEqual(report["test"]["sources"], {DIRECT: 1})
        verified.hold(run, rows, freeze=True)
        label(rows[1], DIRECT)
        with self.assertRaises(verified.Changed):
            verified.hold(run, rows)

    def test_a_label_whose_proof_reopened_refuses_the_benchmark(self):
        run, rows = self.hide(2, reasons=("label_reopened", "previous_turn_by_machine"))
        run["left_out"][0]["proof_valid"] = False
        with self.assertRaisesRegex(cohort.Refused, r"label_reopened \(1\)"):
            verified.check(run, rows)

    def test_a_note_left_out_of_a_later_part_is_still_refused(self):
        run, rows = self.hide(13)
        label(run["left_out"][0], NOTE)
        with self.assertRaisesRegex(Unavailable, "only train"):
            verified.check(run, rows)


class RefusalSweepTest(unittest.TestCase):
    def setUp(self):
        self.direct, self.benchmark = worker.History(":memory:"), worker.History(":memory:")
        self.addCleanup(self.direct.db.close)
        self.addCleanup(self.benchmark.db.close)

    def test_lost_evidence_does_not_use_up_the_sweep(self):
        lost, ready = job(), dict(job(), id=5, axis="shipment_happened", manifest_digest="b" * 64)

        def read(options, report, guard):
            if not options.verified_only:
                raise cohort.Partial("some text")
            if options.run_id == lost["id"]:
                raise cohort.Refused("label_reopened (1)")
            report.update(id=5, status="compared", projection_digest="f" * 64, manifest_digest="b" * 64)

        args = Namespace(run_on="selected", base="/unused", pause_file=None)
        with (patch("worker.cohort.query", return_value=[lost, ready]), patch("worker.admission.Guard"),
              patch("worker.replay.replay", side_effect=read)):
            results = worker.cycle(args, self.direct, self.benchmark)
            self.assertEqual([r["state"] for r in results], ["partial", "partial", "refused", "compared"])
            self.assertIn("label_reopened", json.dumps(results))
            self.assertIsNone(self.benchmark.cached(lost))
            self.assertEqual(self.benchmark.cached(ready), ("compared",))

    def test_a_busy_host_still_ends_the_sweep(self):
        self.direct.record(job(), "partial", {})
        other = dict(job(), id=5, axis="shipment_happened")
        self.direct.record(other, "partial", {})
        args = Namespace(run_on="selected", base="/unused", pause_file=None)
        with (patch("worker.cohort.query", return_value=[job(), other]), patch("worker.admission.Guard"),
              patch("worker.replay.replay", side_effect=Unavailable("Mike has requests in flight")) as fit):
            states = [r["state"] for r in worker.cycle(args, self.direct, self.benchmark) if "projection" in r]
        self.assertEqual(states, ["retry", "queued"])
        fit.assert_called_once()


class ReportTest(PrivateState):
    def test_the_check_names_what_was_lost_without_a_label_or_text(self):
        run, rows = partial()
        run["refused"] = [{"source": NOTE, "reason": "origin_changed", "examples": 1}]
        options = Namespace(run_id=19, base=None, embedding_model="test", reconstruct_vectors=False,
                            seconds=60, pause_file=None, max_tokens=3500, verified_only=True, previous=None)
        report = {}
        with patch("cohort.read_run", return_value=(run, rows[1:])), self.assertRaises(cohort.Refused):
            replay.replay(options, report)
        self.assertEqual(report["refused"], run["refused"])
        self.assertNotIn("fix this", json.dumps(report))


if __name__ == "__main__":
    unittest.main()
