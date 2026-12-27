import json
import math
import tempfile
import unittest
from copy import deepcopy
from importlib.util import find_spec
from pathlib import Path
from unittest.mock import patch

import cohort
import fast_reader as fast
from test_replay import instant
from test_verified import partial

HAS_LIBS = all(find_spec(k) for k in ("numpy", "scipy", "sklearn"))


def bundle(*omit, late=False):
    run, rows = partial(*omit)
    run["policy"]["min_test_groups"] = 1
    for row in rows:
        word = "tested" if row["target"] == "true" else "pending"
        row["spans"]["assistant_turn_end"] = "private_marker " + word
        def chunks(text):
            return {"texts": [text], "model": fast.MODEL,
                    "mean": json.dumps([1, 0] + [0] * 766),
                    "embedded_at": instant(14) if late else row["decided_at"]}
        row["vectors"] = {"prompt": chunks(row["spans"]["operator_request"]),
                          "assistant": chunks(row["spans"]["assistant_turn_end"])}
    model = {"kind": "yes_no", "inputs": [{"low": -1, "high": 1, "always": True, "name": "x", "spread": 1}],
             "weights": [[1]], "base": [0], "temperature": 1}
    head = {"model": model, "run_id": run["id"], "model_digest": "m", "manifest_digest": run["manifest_digest"],
            "expected_right": 2, "expected_loss": math.log1p(math.exp(-1)), "train": 8}
    parts = {}
    for p, label in zip(fast.data.PARTS, cohort.PARTS):
        parts[p] = [{"id": i, "features": {"x": 1 if i % 2 else -1}, "target": str(bool(i % 2)).lower(),
                     "family": f"session:{i}", "source": "turn_receipts_v1"} for i in run[label + "_ids"]]
    return run, rows, fast.data.Cohort(head, parts, "fingerprint")


class TextTest(unittest.TestCase):
    def test_phrases_never_span_roles_sentences_or_receipts(self):
        spans = {"operator_request": "Run tests", "assistant_turn_end": "Tests did pass. Released v12 now",
                 "what_the_tools_show": "never used", "operator_next_message": "later"}
        phrases = list(fast.terms(spans))
        self.assertIn("operator_request/run tests", phrases)
        self.assertIn("assistant_turn_end/tests did pass", phrases)
        self.assertFalse(any(any(word in t for word in ("never", "later", "tests tests", "pass released",
                                                         "released now")) for t in phrases))

    def test_reconstruction_requires_exact_prompt_and_model(self):
        run, rows, _ = bundle(late=True)
        examples, _ = cohort.prepare(run, rows, fast.MODEL, True)
        self.assertEqual(fast.matched(examples, rows, False, False), ([], {}, 0))
        rows[0]["vectors"]["prompt"]["model"] = "other"
        rows[1]["vectors"]["prompt"]["texts"] = ["edited"]
        subset, vectors, late = fast.matched(examples, rows, False, True)
        self.assertEqual(len(subset), 10)
        self.assertEqual(len(vectors), late)
        self.assertEqual(late, 10)
        self.assertEqual([e.id for e in subset], list(range(3, 13)))


@unittest.skipUnless(HAS_LIBS, "Fast comparison requires the language worker environment")
class StudyTest(unittest.TestCase):
    def test_idf_and_vocabulary_must_remain_training_only(self):
        run, rows, _ = bundle()
        examples, _ = cohort.prepare(run, rows, fast.MODEL, True)
        original, _ = fast.text_matrix(examples[:8], examples[8:])
        for e in examples[8:]:
            e.spans["assistant_turn_end"] = "novel word pairs repeated here"
        second, _ = fast.text_matrix(examples[:8], examples[8:])
        self.assertEqual(original.shape, second.shape)
        self.assertEqual((original - second).nnz, 0)

    def test_full_study_keeps_unsettled_roles_and_outcomes_separate(self):
        run, rows, numeric = bundle(3, late=True)
        rows[-1]["source"] = numeric.parts["test"][-1]["source"] = "turn_outcomes_v1"
        rows[7]["vectors"]["assistant"]["texts"] = ["changed"]
        with patch("verified.path_for", return_value=Path("/does/not/exist")):
            result = fast.compare(run, rows, numeric, True)
        self.assertEqual(result["state"], "compared")
        self.assertEqual(result["text_not_verified"]["train"]["left_out"], 1)
        full = result["studies"]["prompt_and_closing"]
        self.assertTrue(full["still_needed"])
        self.assertNotIn("test", full)
        prompt = result["studies"]["prompt"]
        self.assertEqual(prompt["late_vectors"], 11)
        self.assertEqual(prompt["support"]["train"]["rows"], 7)
        self.assertEqual(prompt["test_apart"]["turn_outcomes_v1"]["cases"], 1)
        self.assertEqual(prompt["test"]["cases"], 1)
        self.assertEqual(set(prompt["test"]["methods"]), {"saved", "stored", "unigrams", "word_1_to_3", "stored_and_words"})
        serialized = json.dumps(result)
        for private in ("session:", "private_marker", "turn:", "fix this", "tested", "pending"):
            self.assertNotIn(private, serialized)

    def test_no_late_embeddings_without_explicit_reconstruction(self):
        run, rows, numeric = bundle(late=True)
        report = fast.compare(run, rows, numeric, False)
        self.assertIn("test", report["studies"]["verified_text"])
        for key in ("prompt", "prompt_and_closing"):
            self.assertNotIn("test", report["studies"][key])
            self.assertEqual(report["studies"][key]["support"]["train"]["rows"], 0)

    def test_baseline_and_lineage_must_match_before_fit(self):
        for mutation in ("identifier", "family", "source", "target", "loss", "partition", "proof"):
            run, rows, numeric = bundle()
            if mutation == "loss":
                numeric.meta["expected_loss"] += 0.2
            elif mutation == "partition":
                numeric.parts["cal"].reverse()
            elif mutation == "identifier":
                numeric.meta["run_id"] += 1
            elif mutation == "proof":
                rows[0]["proof_valid"] = False
            else:
                numeric.parts["train"][0][mutation] = "other"
            with self.subTest(mutation=mutation), patch.object(fast, "fit") as fit:
                with self.assertRaises((cohort.Unavailable, fast.data.Unsupported)):
                    fast.compare(run, rows, numeric, False)
                fit.assert_not_called()

    def test_no_report_after_changed_evidence_and_no_refit_for_unchanged_inputs(self):
        snapshot = (*bundle(), "evidence")
        changed = (*deepcopy(snapshot[:-1]), "different")
        with (tempfile.TemporaryDirectory() as folder, patch.object(fast, "software", return_value="abc"),
              patch.object(fast, "compare", side_effect=lambda *_: {"state": "compared"}) as fit):
            root = Path(folder)
            with patch.object(fast, "snapshot", side_effect=[snapshot, changed]), self.assertRaises(cohort.Unavailable):
                fast.run_once(root, 19, True)
            self.assertFalse(list(root.iterdir()))
            with patch.object(fast, "snapshot", return_value=snapshot):
                self.assertEqual(fast.run_once(root, 19, True)["state"], "compared")
                self.assertEqual(fast.run_once(root, 19, True)["state"], "unchanged")
                self.assertEqual(fast.run_once(root, 19, False)["state"], "compared")
                self.assertEqual(fit.call_count, 3)
                for f in root.iterdir():
                    self.assertEqual(f.stat().st_mode & 0o777, 0o600)


class HistoryTest(unittest.TestCase):
    def test_withdrawn_or_revised_proofs_withhold_the_old_score(self):
        report = {"software": "a", "run_id": 20, "evidence_digest": "d", "studies": {"first": 10}}
        with (patch.object(fast, "software", return_value="a"),
              patch.object(fast.runner, "history", return_value=[report]),
              patch.object(fast, "snapshot", side_effect=[["d"], ["e"], cohort.Unavailable("withdrawn")])):
            self.assertEqual(list(fast.history(None, 20)), [report])
            for status in ("invalidated", "unavailable"):
                [rechecked] = fast.history(None, None)
                self.assertEqual(rechecked["state"], status)
                self.assertNotIn("studies", rechecked)


class ProjectionTest(unittest.TestCase):
    def test_query_only_receives_digest_and_identity_from_the_verified_spans(self):
        run, rows, _ = bundle()
        first, second = rows[:2]
        first["source_turn"] = 7
        first["spans"]["operator_request"] = "fix this"
        second["spans"]["operator_request"] = "password=hiddenfromquery"
        equivalent = fast.role_digest(" fix \n this \v")
        self.assertEqual(equivalent, fast.role_digest("fix this"))
        received = {"id": first["id"], "vectors": {"prompt": {}}}
        with patch.object(cohort, "query", return_value=[received]) as query:
            fast.turn_vectors(run, [first, second])
            [wanted] = json.loads(query.call_args.kwargs["wanted"])
            self.assertEqual(wanted, {"id": first["id"], "turn_id": 7, "prompt": equivalent,
                                      "assistant": fast.role_digest(first["spans"]["assistant_turn_end"])})
            self.assertEqual(first["vectors"], received["vectors"])
        with patch.object(cohort, "query", return_value=[received, received]), self.assertRaises(cohort.Unavailable):
            fast.turn_vectors(run, [first])
