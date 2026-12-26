import json
import os
import tempfile
import unittest
from argparse import Namespace
from datetime import datetime, timezone
from importlib.metadata import version
from pathlib import Path
from unittest.mock import patch

import artifacts
import cohort
import handoff
import predict
import reader
from cohort import Unavailable
from compare import experiment, exploration
from test_replay import fixture_examples, snapshot


class EvidenceTest(unittest.TestCase):
    def test_confidence_floor_uses_only_safe_paired_calibration_data(self):
        policy = dict(min_confidence=0.6, min_gain=0.02, protected=["false"], critical=[],
                      error_costs={}, never_wrongly=["true"], cutoffs={"*": 0.6})
        rows = [cohort.Example(i, "calibration", str(i), "true", "false", {}, None) for i in range(20)]
        rows[0].target = "false"
        values = {i: {"true": 0.9, "false": 0.1} for i in range(20)}
        self.assertIsNone(handoff.threshold(rows, values, policy))
        values[0] = {"true": 0.7, "false": 0.3}
        self.assertEqual(handoff.threshold(rows, values, policy), 0.9)
        self.assertIsNone(handoff.threshold(rows[1:], values, policy))
        self.assertIsNone(handoff.threshold(rows, values, dict(policy, whole_call=True)))
        self.assertIsNone(handoff.threshold(rows, values, dict(policy, cutoffs=None)))

    def test_checked_item_and_proof_are_required(self):
        run, rows = snapshot()
        run.update(point="correction_classifier", variant="correction_classifier_v3", axis="corrects_prior_turn")
        for row in rows:
            row.update(source="blind_check", writer="operator")
            row["spans"]["operator_next_message"] = "What about the tests?"
        prepared, _ = cohort.prepare(run, rows, "test", False)
        self.assertEqual(len(prepared), 12)
        rows[0]["proof_valid"] = False
        with self.assertRaisesRegex(Unavailable, "proof"):
            cohort.validate(run, rows)
        rows[0].update(proof_valid=True, source="turn_review_blind_v1")
        with self.assertRaisesRegex(Unavailable, "Ineligible"):
            cohort.validate(run, rows)

    def test_lesson_excludes_outcomes_and_verdict_excludes_unverified_use(self):
        run, rows = snapshot()
        run.update(point="lesson_supply", variant="lesson_selection_v1", axis="applicable")
        for row in rows:
            row.update(source="lesson_receipt", writer="session",
                       spans={"prompt": "build", "lesson": "check the revision", "assistant_turn_end": "failed"})
        rows[2]["chance"] = 0.05
        prepared, _ = cohort.prepare(run, rows, "test", False)
        self.assertEqual(list(prepared[0].spans), ["prompt", "lesson"])
        report = exploration(prepared, {"constant": ["true"] * len(rows)})
        self.assertEqual(report["natural"]["constant"]["answered"], 11)
        self.assertLess(report["weighted_floor_0.0"]["effective_rows"], 3)
        run.update(point="supply_verdict", variant="supply_verdict_v6", axis="situation_met")
        for row in rows:
            row["source"] = "lesson_applied"
        prepared, _ = cohort.prepare(run, rows, "test", False)
        self.assertIn("assistant_turn_end", prepared[0].spans)
        run["axis"] = "acted_on_memory"
        with self.assertRaises(Unavailable):
            cohort.validate(run, rows)

    def test_inference_requires_model_available_and_exact_role_spans(self):
        run, rows = snapshot()
        doc = {**run, "created_at": run["finished_at"]}
        item = {**run, "available_at": run["finished_at"], "decided_at": run["finished_at"],
                "spans": {"operator_request": "check", "assistant_turn_end": "done"}}
        self.assertEqual(predict.example(doc, item, "frozen").spans, item["spans"])
        with self.assertRaisesRegex(Unavailable, "unavailable"):
            predict.example(doc, dict(item, decided_at=rows[0]["decided_at"]), "frozen")
        with self.assertRaisesRegex(Unavailable, "mismatch"):
            predict.example(doc, dict(item, axis="delivery"), "frozen")
        item["spans"]["incumbent"] = "true"
        with self.assertRaisesRegex(Unavailable, "reviewed"):
            predict.example(doc, item, "frozen")


class ArtifactTest(unittest.TestCase):
    def test_real_heads_and_adapter_reproduce_scores_and_reject_tampering(self):
        import torch
        from transformers import Qwen3Config, Qwen3Model

        torch.manual_seed(2)
        config = Qwen3Config(vocab_size=64, hidden_size=16, intermediate_size=32, num_hidden_layers=1,
                             num_attention_heads=2, num_key_value_heads=1, head_dim=8, use_cache=False)
        run, rows = snapshot()
        run.update(id=7, manifest_digest="a" * 64,
                   context_head=dict(model={"weights": [[1.0]]}, digest="3" * 64))
        for row in rows:
            row["context_inputs"] = {"gemma128_v1.prompt.003": 0.6}
        cases = fixture_examples()
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ, XDG_STATE_HOME=folder):
            base = Path(folder) / "base"
            Qwen3Model(config).save_pretrained(base)
            cases[-1].replays = {"prior reader": "false"}
            weights, predictions = {}, {}
            result = experiment(cases, reader.load_base(base), 1234, 2, lambda: None,
                                artifacts=weights, candidate=predictions)
            baseline = "replayed_" + cohort.digest("prior reader")
            self.assertEqual(result["comparisons"]["tuned_vs_" + baseline]["pairs"], 1)
            result.update(code_digest=artifacts.code_digest(), evidence_digest=cohort.digest([run, rows]),
                          tokenized_digest="b" * 64, base_digest="c" * 64, rank=reader.RANK,
                          embedding_model="test", vector_scope="as_of", seed=1234, max_tokens=128,
                          torch=version("torch"), transformers=version("transformers"),
                          comparison="same_examples", available_text={}, matched={})
            candidate = handoff.create(run, result, cases, predictions, cohort.validate(run, rows))
            key = artifacts.store(run, result, weights, candidate)
            doc, selected, _ = artifacts.open_model(key)
            self.assertEqual(selected, min(weights, key=lambda k: result["scores"][k]["validation_loss"]))
            with patch("artifacts.cohort.read_run", return_value=(run, rows)):
                artifacts.verify_evidence(doc)
                original = rows[0]["target"]
                rows[0]["target"] = "changed"
                with self.assertRaisesRegex(Unavailable, "evidence"):
                    artifacts.verify_evidence(doc)
                rows[0]["target"] = original
            for name in ("stored", "frozen", "tuned"):
                doc, kind, tensors = artifacts.open_model(key, name)
                preds = []
                for e in cases[-2:]:
                    model = None if kind == "stored" else reader.load_base(base)
                    score = predict.logits(tensors, e, model, kind, reader.RANK)
                    preds.append(score[0] / doc["scores"][kind]["temperature"])
                y = torch.tensor([doc["classes"].index(e.target) for e in cases[-2:]])
                loss = torch.nn.functional.cross_entropy(torch.stack(preds), y).item()
                self.assertAlmostEqual(loss, result["scores"][name]["log_loss"], places=5)
            # The CLI path checks the actual evidence digest before and after inference.
            options = Namespace(reader="tuned", digest=key, base=base, seconds=60, pause_file=None)
            now = datetime.now(timezone.utc).isoformat()
            item = {**run, "available_at": now, "decided_at": now,
                    "spans": {"operator_request": "check", "assistant_turn_end": "done"}}
            with (patch("predict.admission.Guard"), patch("predict.artifacts.verify_evidence") as verified,
                  patch("reader.check_base", return_value="c" * 64),
                  patch("reader.free_bytes", return_value=32 << 30),
                  patch("transformers.AutoTokenizer.from_pretrained") as tokenizer):
                tokenizer.return_value.encode.return_value = [1, 2]
                answer = predict.infer(options, item)
                self.assertEqual(verified.call_count, 2)
                self.assertTrue(answer["shadow_only"])
                self.assertAlmostEqual(sum(answer["probabilities"].values()), 1, places=6)
                options.compare = True
                answers = predict.infer(options, item)
                self.assertEqual(answers["readers"]["tuned"]["probabilities"], answer["probabilities"])
                self.assertEqual(set(answers["readers"]), {"frozen", "tuned"})
                self.assertEqual(answers["unavailable"], ["stored"])
            directory = artifacts.private_root() / "artifacts" / key
            self.assertNotIn("fix this", (directory / "manifest.json").read_text())
            settings = dict(policy=run["policy"], latest_run_id=run["id"])
            with (patch("handoff.cohort.read_run", return_value=(run, rows, settings)) as snapshot_query,
                  patch("reader.verify_files", return_value=result["base_digest"]),
                  patch("reader.free_bytes", return_value=16 << 30)):
                bundle = handoff.export(key, base, None, 60)
                snapshot_query.assert_called_once_with(7, settings=True)
                self.assertEqual(json.loads(bundle["handoff_json"]), candidate)
                self.assertEqual(candidate["examples_digest"], cohort.digest(bundle["examples"]))
                compact = json.loads(bundle["compact_json"])
                self.assertEqual(candidate["compact_digest"], cohort.digest(compact))
                self.assertEqual(set(compact["inputs"]), {"11", "12"})
                self.assertNotIn("context_head", bundle["run"])
                for name in ("manifest.json", "handoff.json"):
                    self.assertNotIn("gemma128_v1", (directory / name).read_text())
                self.assertEqual([r["example_id"] for r in candidate["rows"]], [9, 10, 11, 12])
                self.assertNotIn("fix this", json.dumps(bundle))
                settings["latest_run_id"] += 1
                with self.assertRaisesRegex(Unavailable, "changed"):
                    handoff.export(key, base, None, 60)
                settings["latest_run_id"] = run["id"]
                (directory / "handoff.json").write_bytes(b"{}")
                with self.assertRaisesRegex(Unavailable, "digest"):
                    handoff.export(key, base, None, 60)
            (directory / "stored.safetensors").write_bytes(b"wrong")
            with self.assertRaisesRegex(Unavailable, "weight digest"):
                artifacts.open_model(key, "stored")
            (directory / "manifest.json").write_text(json.dumps({**doc, "axis": "delivery"}))
            with self.assertRaisesRegex(Unavailable, "manifest digest"):
                artifacts.open_model(key)
