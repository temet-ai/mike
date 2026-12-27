import json
import os
import tempfile
import unittest
from argparse import Namespace
from copy import deepcopy
from pathlib import Path
from unittest.mock import Mock, patch

import artifacts
import cohort
import replay
import verified
import worker
from cohort import Unavailable
from test_replay import instant, snapshot
from test_worker import job

HIDDEN = ("spans", "target", "incumbent", "vectors", "whole_point")


def partial(*ids, reasons=("previous_turn_by_machine",)):
    """The full run, with some examples reduced to what manifest.sql says of them."""
    run, rows = snapshot()
    for row in rows:
        row["spans"]["operator_request"] += "!" * row["id"]
    run.update(id=19, manifest_digest="a" * 64, reserved=0, decision="insufficient",
               policy=dict(run["policy"], min_gain=0.1, protected=None))
    left_out = [{**{k: v for k, v in row.items() if k not in HIDDEN}, "reasons": list(reasons)}
                for row in rows if row["id"] in ids]
    return dict(run, left_out=left_out), [row for row in rows if row["id"] not in ids]


class PrivateState(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        state = patch.dict(os.environ, XDG_STATE_HOME=folder.name)
        state.start()
        self.addCleanup(state.stop)
        self.state = Path(folder.name)


class SelectionTest(PrivateState):
    def test_keeps_the_split_and_counts_each_omission(self):
        run, rows = partial(2, 5, 9)
        run["left_out"][0]["reasons"].append("reclassified")
        kept = verified.check(run, rows)
        self.assertEqual([(row["id"], part) for row, part in kept],
                         [(i, "train") for i in (1, 3, 4, 6, 7, 8)] + [(10, "calibration"), (11, "test"), (12, "test")])
        report = verified.summary(run)
        self.assertEqual({part: (r["examples"], r["left_out"]) for part, r in report.items()},
                         {"train": (8, 2), "calibration": (2, 1), "test": (2, 0)})
        self.assertEqual(report["train"]["reasons"], {"previous_turn_by_machine": 2, "reclassified": 1})

    def test_direct_comparison_still_needs_every_example(self):
        run, rows = partial(2)
        with self.assertRaises(cohort.Partial):
            cohort.validate(run, rows)
        with patch("artifacts.cohort.read_run", return_value=(run, rows)), self.assertRaises(Unavailable):
            artifacts.verify_evidence({"id": 19, "manifest_digest": run["manifest_digest"],
                                       "evidence_digest": cohort.digest([run, rows])})
        with self.assertRaisesRegex(Unavailable, "direct"):
            verified.check(*partial())
        with self.assertRaisesRegex(Unavailable, "part of a run"):
            artifacts.store(run, {"projection_digest": "b" * 64}, {}, {})

    def test_an_example_that_no_longer_counts_is_never_an_omission(self):
        run, rows = partial(2)
        for changed in ((run, rows[1:]), (dict(run, left_out=[]), rows), (run, rows + [snapshot()[1][1]])):
            with self.assertRaises(Unavailable) as refusal:
                verified.check(*changed)
            self.assertNotIsInstance(refusal.exception, cohort.Partial)
            with self.assertRaises(Unavailable) as refusal:
                cohort.validate(*changed)
            self.assertNotIsInstance(refusal.exception, cohort.Partial)

    def test_changed_or_unexplained_evidence_refuses_the_benchmark(self):
        for reasons in (["dialogue_changed"], ["receipt_unproven"], ["turn_withdrawn"], ["request_changed"],
                        ["previous_request_changed"], ["a_later_reason"], [],
                        ["previous_turn_by_machine", "dialogue_changed"]):
            with self.subTest(reasons=reasons), self.assertRaisesRegex(Unavailable, "changed or cannot be explained"):
                verified.check(*partial(2, reasons=reasons))

    def test_only_an_omitted_example_can_be_missing_its_label(self):
        run, rows = partial(2)
        rows[0].pop("target")
        with self.assertRaises(Unavailable):
            verified.check(run, rows)
        run, rows = partial()
        rows[0]["target"] = None
        with self.assertRaises(Unavailable):
            cohort.validate(run, rows)

    def test_omitted_examples_keep_their_cutoffs_proof_and_groups(self):
        for field, value in (("proof_valid", False), ("known_at", instant(10)), ("decided_at", instant(11)),
                             ("role", "test_only"), ("source", "blind_check"), ("item_key", "turn:3")):
            with self.subTest(field=field), self.assertRaises(Unavailable):
                run, rows = partial(2)
                run["left_out"][0][field] = value
                verified.check(run, rows)
        run, rows = partial(2)
        run["left_out"][0].update(group_key="session:11", family="session:11")
        with self.assertRaisesRegex(Unavailable, "crosses"):
            verified.check(run, rows)

    def test_only_turn_receipts_have_this_benchmark(self):
        run, rows = partial(2)
        with self.assertRaisesRegex(Unavailable, "Only turn receipts"):
            verified.check(dict(run, axis="delivery"), rows)

    def test_first_fit_freezes_and_any_later_change_is_refused(self):
        run, rows = partial(2, 9)
        verified.hold(run, rows)
        self.assertFalse(verified.path_for(run).exists())
        first = verified.hold(run, rows, freeze=True)
        path = verified.path_for(run)
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        for words in ("fix this", "done", "session:1", "previous_turn"):
            self.assertNotIn(words, path.read_text())
        later = deepcopy(rows)
        later[0].update(vectors={"prompt": "embedded later"}, replays={"another model": "true"}, incumbent="true")
        self.assertEqual(verified.hold(run, later, freeze=True), first)

        def relabel(run, rows):
            rows[0]["target"] = "false"

        def reword(run, rows):
            rows[0]["spans"]["operator_request"] = "fix that"

        def reclassify(run, rows):
            run["left_out"][0]["reasons"].append("reclassified")

        def revise(run, rows):
            run["left_out"][0]["revision"] = 2

        def recover(run, rows):
            run["left_out"].pop(0)
            rows.insert(1, snapshot()[1][1])

        def lose(run, rows):
            run["left_out"].insert(0, partial(1)[0]["left_out"][0])
            rows.pop(0)

        for change in (relabel, reword, reclassify, revise, recover, lose):
            for freeze in (False, True):
                altered = deepcopy((run, rows))
                change(*altered)
                with self.subTest(change=change.__name__), self.assertRaises(verified.Changed):
                    verified.hold(*altered, freeze=freeze)

    def test_finished_benchmark_is_proven_again_before_use(self):
        run, rows = partial(2)
        report = {"id": 19, "projection_digest": verified.hold(run, rows)["selection_digest"]}
        with patch("verified.cohort.read_run", return_value=(run, rows)) as read:
            with self.assertRaisesRegex(verified.Changed, "frozen"):
                verified.recheck(report)
            verified.hold(run, rows, freeze=True)
            verified.recheck(report)
            read.return_value = (dict(run, left_out=[]), rows)
            with self.assertRaises(verified.Changed):
                verified.recheck(report)
            read.side_effect = Unavailable("Could not read this manifest")
            with self.assertRaises(Unavailable) as failed:
                verified.recheck(report)
            self.assertNotIsInstance(failed.exception, verified.Changed)

    def test_evidence_is_read_again_during_a_fit(self):
        guard, evidence = Mock(), partial(2)
        with (patch("verified.time.monotonic", return_value=0) as clock,
              patch("verified.cohort.read_run", return_value=evidence) as read):
            watch = verified.Watch(guard, 19, cohort.digest(list(evidence)))
            watch()
            read.assert_not_called()
            clock.return_value = verified.RECHECK_SECONDS
            watch()
            watch()
            read.assert_called_once_with(19)
            evidence[0]["left_out"][0]["proof_valid"] = False
            with self.assertRaises(verified.Changed):
                watch(force=True)
            self.assertEqual(guard.call_count, 4)


class BenchmarkTest(PrivateState):
    def fit(self, evidence, **changes):
        from transformers import Qwen3Config, Qwen3Model

        import reader

        base = self.state / "base"
        if not base.exists():
            Qwen3Model(Qwen3Config(vocab_size=64, hidden_size=16, intermediate_size=32, num_hidden_layers=1,
                                   num_attention_heads=2, num_key_value_heads=1, head_dim=8,
                                   use_cache=False)).save_pretrained(base)
        options = Namespace(run_id=19, base=base, embedding_model="test", reconstruct_vectors=False,
                            seconds=600, pause_file=None, max_tokens=3500, verified_only=True, previous=None)
        vars(options).update(changes)
        report = {}
        with (patch("cohort.read_run", return_value=evidence), patch("replay.check_base", return_value="c" * 64),
              patch("reader.free_bytes", return_value=32 << 30),
              patch("transformers.AutoTokenizer.from_pretrained") as tokenizer,
              patch("replay.load_base", side_effect=reader.load_base) as load):
            tokenizer.return_value.apply_chat_template.side_effect = lambda messages, **_: messages[1]["content"]
            tokenizer.return_value.encode.side_effect = lambda text, **_: [1 + len(text) % 60, 4, 3]
            try:
                replay.replay(options, report, Mock())
            finally:
                self.loaded = load.call_count
        return report

    def test_language_readers_share_the_verified_examples_and_save_no_model(self):
        run, rows = partial(2, 5)
        for row in rows:
            row.update(incumbent="true", replays={"another model": "true"})
        report = self.fit((run, rows))
        self.assertEqual(report["status"], "compared")
        self.assertEqual(set(report["scores"]), {"majority", "frozen", "tuned"})
        self.assertEqual(set(report["comparisons"]), {"frozen_vs_majority", "tuned_vs_majority", "tuned_vs_frozen"})
        self.assertEqual({c["pairs"] for c in report["comparisons"].values()}, {2})
        self.assertEqual({c["missing"] for c in report["comparisons"].values()}, {0})
        self.assertEqual(report["available_text"]["train"]["rows"], 6)
        self.assertEqual(report["text_not_verified"]["train"]["left_out"], 2)
        self.assertEqual(report["projection"], verified.PROJECTION)
        self.assertNotEqual(report["projection_digest"], report["manifest_digest"])
        self.assertTrue(report["offline_only"])
        for absent in ("artifact_digest", "decides_from", "matched"):
            self.assertNotIn(absent, report)
        self.assertFalse((self.state / "mike/language/artifacts").exists())
        self.assertNotIn("fix this", json.dumps(report))
        # A second fit on this manifest needs the same frozen selection.
        with self.assertRaises(verified.Changed):
            self.fit(partial(2, 6))
        self.assertEqual(self.loaded, 0)

    def test_eligibility_check_reads_without_freezing(self):
        report = self.fit(partial(2), base=None)
        self.assertEqual(report["status"], "eligible_before_tokenization")
        self.assertFalse((self.state / "mike").exists())

    def test_too_few_verified_examples_never_load_a_model(self):
        with self.assertRaisesRegex(replay.Insufficient, "Test needs 2"):
            self.fit(partial(11))
        self.assertEqual(self.loaded, 0)

    def test_only_new_verified_groups_justify_another_fit(self):
        run, rows = partial(2, 5)
        previous = self.fit((run, rows))
        with self.assertRaisesRegex(replay.Insufficient, "more new independent training groups"):
            self.fit((dict(run, manifest_digest="b" * 64), rows), previous=previous)
        self.assertEqual(self.loaded, 0)


    def test_excluded_groups_do_not_justify_a_refit(self):
        run, rows = partial(2, 5)
        prior = self.fit((run, rows))
        self.assertEqual(len(prior["_fit_groups"]), 6)
        self.assertNotIn("_fit_groups", verified.public(prior))
        prior["scores"]["frozen"]["learning_curve"] = [
            {"calibration_correct": 0}, {"calibration_correct": 1}]
        added = [dict(rows[i], id=20+i, item_key=f"turn:{20+i}", group_key=f"x{i}", family=f"x{i}")
                 for i in range(2)]
        run["train_ids"].extend([20, 21])
        run.update(manifest_digest="b" * 64)
        with (patch("replay.tokenize", side_effect=lambda items, *_: [i for i in items if i.id < 20]),
              self.assertRaisesRegex(replay.Insufficient, "2 more new independent training groups")):
            self.fit((run, rows + added), previous=prior)
        self.assertEqual(self.loaded, 0)
        run.update(manifest_digest="c" * 64)
        for row in added:
            row["spans"] = dict(row["spans"], operator_request="x" * 1000)
        with self.assertRaisesRegex(replay.Insufficient, "2 more new independent training groups"):
            self.fit((run, rows + added), previous=prior)
        self.assertEqual(self.loaded, 0)


class SweepTest(PrivateState):
    def setUp(self):
        super().setUp()
        self.direct, self.benchmark = worker.History(":memory:"), worker.History(":memory:")
        self.addCleanup(self.direct.db.close)
        self.addCleanup(self.benchmark.db.close)
        self.args = Namespace(run_on="selected", base="/unused", pause_file=None)

    def sweep(self, request):
        with patch("worker.cohort.query", return_value=[request]), patch("worker.admission.Guard"):
            return worker.cycle(self.args, self.direct, self.benchmark)

    def fake(self, options, report, guard):
        if not options.verified_only:
            raise cohort.Partial("some text")
        report.update(id=4, status="compared", projection_digest="f" * 64, manifest_digest="a" * 64)

    def test_benchmark_follows_a_refused_comparison_in_its_own_history(self):
        with patch("worker.replay.replay", side_effect=self.fake) as fit, patch("worker.verified.recheck") as recheck:
            self.assertEqual([r["state"] for r in self.sweep(job())], ["partial", "compared"])
            recheck.assert_not_called()
            again = self.sweep(job())
            self.assertEqual([(r["state"], r["outcome"]) for r in again], [("cached", "partial"), ("cached", "compared")])
            recheck.assert_called_once()
            recheck.side_effect = verified.Changed("a receipt was withdrawn")
            self.assertEqual(self.sweep(job())[1]["state"], "invalidated")
            self.assertEqual(fit.call_count, 2)
        self.assertEqual(self.direct.completed(), {})
        self.assertEqual([r["state"] for r in self.direct.list()], ["partial", "running"])
        self.assertEqual([r["state"] for r in self.benchmark.list()], ["invalidated", "compared", "running"])

    def test_a_bad_direct_read_cannot_starve_an_unrelated_benchmark(self):
        self.direct.record(job(), "partial", {})
        other = dict(job(), id=5, axis="shipment_happened")

        def transient(options, report, guard):
            if options.run_id == 5:
                raise Unavailable("withdrawn")
            self.fake(options, report, guard)
            report["_fit_groups"] = ["private"]

        with (patch("worker.cohort.query", return_value=[other, job()]),
              patch("worker.admission.Guard"), patch("worker.replay.replay", side_effect=transient)):
            first = worker.cycle(self.args, self.direct, self.benchmark)
            self.assertEqual(first[-1]["state"], "queued")
            second = worker.cycle(self.args, self.direct, self.benchmark)
            self.assertEqual(second[-1]["state"], "compared")
            self.assertNotIn("private", json.dumps(second + self.benchmark.list()))
            self.assertIn("private", json.dumps(self.benchmark.completed()))

    def test_no_benchmark_without_a_partial_comparison(self):
        def refuse(options, report, guard):
            raise Unavailable("Withdrawn")

        with patch("worker.replay.replay", side_effect=refuse) as fit:
            self.assertEqual([r["state"] for r in self.sweep(job())], ["retry"])
            fit.assert_called_once()
        self.direct.record(job(), "partial", {})
        review = dict(job(), axis="delivery")
        self.direct.record(review, "partial", {})
        with patch("worker.replay.replay") as fit:
            self.assertEqual(len(self.sweep(review)), 1)
            fit.assert_not_called()
