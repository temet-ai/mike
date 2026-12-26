import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import cohort
import reader
from cohort import Unavailable
from compare import experiment, paired
from replay import choose


def instant(day):
    return f"2025-01-{day:02}T00:00:00Z"


def snapshot():
    run = {
        "variant": "turn_judge_stop_v1", "point": "turn_judge", "axis": "check_happened",
        "train_ids": list(range(1, 9)), "calibration_ids": [9, 10], "test_ids": [11, 12],
        "windows": {"from": instant(1), "calibration_from": instant(9),
                    "test_from": instant(11), "to": instant(12)},
        "finished_at": instant(13), "policy": {"min_class_examples": 2, "min_test_groups": 2},
    }
    spans = {"operator_request": "fix this", "assistant_turn_end": "done",
             "what_the_tools_show": {"check": "label"}, "_learning": {"answer": 1}}
    rows = [{"id": i, "item_key": f"turn:{i}", "group_key": f"session:{i}", "family": f"session:{i}",
             "role": "fit", "proof_valid": True, "writer": "code", "source": "turn_receipts_v1", "version": 1,
             "whole_point": False,
             "decided_at": instant(i), "known_at": instant(i), "spans": spans.copy(),
             "target": str(bool(i % 2)).lower(), "incumbent": None, "vectors": None}
            for i in range(1, 13)]
    return run, rows


def fixture_examples():
    run, rows = snapshot()
    examples, _ = cohort.prepare(run, rows, "test", False)
    for row in examples:
        row.vector = [1.0, float(row.id % 3)]
        row.tokens = [1, row.id, 4, 3]
    return examples


class EligibilityTest(unittest.TestCase):
    def test_full_exchange_is_chronological_and_cannot_be_shortened(self):
        fields = dict(earlier_request="a" * 401, answer_before_the_request="b" * 601,
                      operator_request="c" * 1001, assistant_turn_end="d" * 3001,
                      assistant_last_message="e" * 1501, operator_next_message="f" * 2001)
        source = dict(reversed(fields.items()))
        source.update(assistant_said_while_working="progress only", what_the_tools_show="secret receipt")
        whole = cohort.spans_for("turn_judge_v5", source)
        self.assertEqual(list(whole.items()), list(fields.items()))
        with self.assertRaisesRegex(Unavailable, "clipped"):
            cohort.spans_for("turn_judge_v5", dict(source, assistant_turn_end="d" * 3000))
        with self.assertRaisesRegex(Unavailable, "author"):
            cohort.spans_for("turn_judge_program_v3", source)
        with self.assertRaisesRegex(Unavailable, "role"):
            cohort.spans_for("turn_judge_stop_v1", {"operator_request": "what", "assistant_said_while_working": "done"})
        item = fixture_examples()[0]
        item.spans = whole
        item.tokens = None
        tokenizer = Mock()
        tokenizer.encode.return_value = [1] * 3501
        self.assertEqual(reader.tokenize([item], tokenizer, "reaction", 3500), [])
        prompt = tokenizer.apply_chat_template.call_args.args[0][1]["content"]
        for field in fields.values():
            self.assertIn(field, prompt)
        self.assertNotIn("progress only", prompt)
        self.assertIsNone(item.tokens)

    def test_targeted_blind_checks_never_enter_validation_or_test(self):
        run, rows = snapshot()
        run["axis"] = "delivery"
        for row in rows:
            row.update(source="blind_check", writer="operator")
        for index in (1, 9, 11):
            rows[index]["source"] = "blind_check_hard"
        data, missing = cohort.prepare(run, rows, "test", False)
        self.assertIn(2, {e.id for e in data})
        self.assertNotIn(10, {e.id for e in data})
        self.assertNotIn(12, {e.id for e in data})
        self.assertEqual(missing["unusable_text"], {"targeted check outside training": 2})

    def test_masks_future_evidence_and_excludes_legacy(self):
        run, rows = snapshot()
        self.assertEqual(cohort.spans_for(run["variant"], rows[0]["spans"]),
                         {"operator_request": "fix this", "assistant_turn_end": "done"})
        reply = dict(rows[0]["spans"], operator_next_message="you missed a file")
        with self.assertRaises(Unavailable):
            cohort.spans_for(run["variant"], reply)
        self.assertIn("operator_next_message", cohort.spans_for("correction_classifier_v3", reply))
        del reply["operator_next_message"]
        with self.assertRaises(Unavailable):
            cohort.spans_for("turn_judge_v5", reply)
        run["variant"] = "turn_judge_v4"
        with self.assertRaises(Unavailable):
            cohort.validate(run, rows)

    def test_rejects_changed_partitions_and_late_labels(self):
        for field, value in (("role", "test_only"), ("known_at", instant(10)), ("family", "session:11"),
                             ("writer", "model"), ("source", "operator_kind"), ("version", 2),
                             ("decided_at", instant(11)), ("item_key", "turn:2")):
            with self.subTest(field=field):
                run, rows = snapshot()
                rows[0][field] = value
                with self.assertRaises(Unavailable):
                    cohort.validate(run, rows)
        run, rows = snapshot()
        with self.assertRaises(Unavailable):
            cohort.validate(run, rows[1:])
        run["train_ids"].append(11)
        with self.assertRaises(Unavailable):
            cohort.validate(run, rows)

    def test_no_secret_or_partial_vectors(self):
        run, rows = snapshot()
        rows[0]["spans"]["operator_request"] = "API_KEY = dontuse"
        examples, report = cohort.prepare(run, rows, "test", False)
        self.assertEqual(report["unusable_text"], {"possible secret": 1})
        self.assertTrue(all(e.id != 1 for e in examples))
        self.assertEqual(report["unusable_vectors"], {"missing vector": 11})
        self.assertTrue(all(e.vector is None for e in examples))

    def test_later_computation_requires_identical_text_and_separate_scope(self):
        item = {"texts": ["fix", "this"], "model": "test", "embedded_at": instant(2),
                "mean": json.dumps([1.0] * 768)}
        fields = {"operator_request": "fix this"}
        row = {"vectors": {"prompt": item}, "decided_at": instant(1)}
        with self.assertRaisesRegex(Unavailable, "late"):
            cohort.vector_for(fields, row, "test", False)
        values, late = cohort.vector_for(fields, row, "test", True)
        self.assertTrue(late)
        self.assertAlmostEqual(sum(x * x for x in values), 1)
        with self.assertRaisesRegex(Unavailable, "space"):
            cohort.vector_for(fields, row, "other", True)
        item["texts"] = ["fix", "that"]
        with self.assertRaisesRegex(Unavailable, "differs"):
            cohort.vector_for(fields, row, "test", True)

    def test_matching_does_not_make_missing_comparisons_into_losses(self):
        run, _ = snapshot()
        examples = fixture_examples()
        report = {}
        self.assertEqual(choose(examples, run["policy"], report), examples)
        self.assertEqual(report["comparison"], "same_examples")
        examples[-1].vector = None
        self.assertEqual(choose(examples, run["policy"], report), examples)
        self.assertEqual(report["comparison"], "language_only")
        cases = examples[-2:]
        metrics = paired(cases, ["false", None], ["true", "false"], 22)
        self.assertEqual(metrics["pairs"], 1)
        self.assertEqual(metrics["missing"], 1)
        self.assertEqual(metrics["wins"], 1)
        self.assertNotIn("interval_95", metrics)

    def test_host_gate_and_offline_base(self):
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            suspended = directory / "paused"
            gate = reader.Budget(600, suspended)
            with patch.object(reader, "free_bytes", return_value=8 << 30):
                gate()
                with self.assertRaisesRegex(Unavailable, "memory"):
                    gate(5 << 30)
                with self.assertRaisesRegex(Unavailable, "clean"):
                    reader.check_base(directory, gate)
                suspended.touch()
                with self.assertRaisesRegex(Unavailable, "paused"):
                    gate()
        with self.assertRaisesRegex(Unavailable, "time"):
            reader.Budget(0, None)()
        self.assertEqual(os.environ["CUDA_VISIBLE_DEVICES"], "")
        self.assertEqual(os.environ["HF_HUB_OFFLINE"], "1")


class EncoderTest(unittest.TestCase):
    def test_tiny_cpu_model_runs_all_paths_twice_from_one_clean_base(self):
        import torch
        from transformers import Qwen3Config, Qwen3Model

        torch.manual_seed(12)
        config = Qwen3Config(vocab_size=64, hidden_size=16, intermediate_size=32,
                             num_hidden_layers=1, num_attention_heads=2, num_key_value_heads=1,
                             head_dim=8, use_cache=False)
        with tempfile.TemporaryDirectory() as folder:
            Qwen3Model(config).save_pretrained(folder)
            outputs = []
            for _ in range(2):
                model = reader.load_base(folder)
                before = {k: p.clone() for k, p in model.named_parameters()}
                result = experiment(fixture_examples(), model, 1729, 2, lambda: None)
                self.assertTrue(all(torch.equal(before[k], p) for k, p in model.named_parameters()))
                self.assertEqual(set(result["scores"]), {"majority", "recorded", "stored", "frozen", "tuned"})
                self.assertGreater(result["scores"]["tuned"]["adapter_parameters"], 0)
                self.assertEqual(result["comparisons"]["tuned_vs_stored"]["pairs"], 2)
                self.assertEqual(result["comparisons"]["tuned_vs_recorded"]["pairs"], 0)
                outputs.append(result)
            self.assertEqual(outputs[0], outputs[1])
