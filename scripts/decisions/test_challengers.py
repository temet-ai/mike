import json
import math
import tempfile
import unittest
from copy import deepcopy
from importlib.util import find_spec
from pathlib import Path
from unittest.mock import patch

from challengers import data, evaluate, runner


def day(i):
    return f"2026-01-{i:02d}T00:00:00+00:00"


def fixture():
    head = {
        "run_id": 1, "point": "turn_judge", "axis": "check", "variant": "v1",
        "learner_version": 3, "manifest_digest": "manifest", "model_digest": "model",
        "windows": dict(zip(("from", "calibration_from", "test_from", "to"), map(day, (1, 5, 9, 12)))),
        "finished_at": day(13), "train": 4, "cal": 4, "test": 4,
        "expected_right": 4, "expected_loss": math.log1p(math.exp(-1)),
        "model": {"kind": "yes_no", "weights": [[1]], "base": [0], "temperature": 1,
                  "inputs": [{"name": "x", "spread": 2, "low": -2, "high": 2, "always": True}]},
    }
    rows = [{"id": i, "item_key": f"secret-item-{i}", "family": f"f{i}", "group_key": f"g{i}",
             "part": data.PARTS[i // 4], "source": "source1", "approved": True,
             "target": "true" if i % 2 else "false", "features": {"x": 9 if i % 2 else -10},
             "decided_at": day(i + 1), "known_at": day(i + 1)} for i in range(12)]
    return head, rows


class Eligibility(unittest.TestCase):
    def test_do_not_rebuild_a_partial_manifest(self):
        h, r = fixture()
        with self.assertRaises(data.Unsupported):
            data.validate(h, r[:-1])
        with self.assertRaises(data.Unsupported):
            data.validate({**h, "error": "reopened"}, r)

    def test_keep_windows_independent(self):
        for key in (*data.KEYS, "id", "source", "known_at", "decided_at"):
            with self.subTest(key=key), self.assertRaises(data.Unsupported):
                h, r = fixture()
                if key == "source":
                    r[4][key] = "session_observation_v1"
                elif key.endswith("_at"):
                    r[0][key] = day(7)
                else:
                    r[0][key] = r[-1][key]
                data.validate(h, r)

    def test_related_filters_by_earlier_task_even_when_second_cutoff_is_later(self):
        h, r = fixture()
        primary = data.validate(h, r)
        other = deepcopy(primary)
        self.assertEqual(primary.related(other), [])
        other.meta["axis"] = "ship"
        rows = other.parts["train"]
        rows[0]["group_key"] = r[7]["family"]
        rows[1]["known_at"] = day(5)
        rows[2]["item_key"] = r[10]["item_key"]
        self.assertEqual(primary.related(other), [rows[3]])
        other.meta["variant"] = "another"
        self.assertEqual(primary.related(other), [])


@unittest.skipUnless(find_spec("numpy"), "NumPy required for numeric comparisons")
class Comparison(unittest.TestCase):
    def test_mask_only_wholly_absent_auxiliary_inputs(self):
        h, r = fixture()
        m = h["model"]
        m["inputs"].append(dict(m["inputs"][0], name="other", low=1))
        with self.assertRaises(data.Unsupported):
            data.matrix(r, m)
        values = data.matrix(r, m, auxiliary=True)
        self.assertEqual(values[:2].tolist(), [[-1, 0], [1, 0]])
        r[1]["features"]["other"] = 1
        with self.assertRaises(data.Unsupported):
            data.matrix(r, m, auxiliary=True)

    def test_confident_mistakes_use_the_production_loss_ceiling(self):
        import numpy as np

        h, _ = fixture()
        h.update(expected_right=0, expected_loss=-math.log(1e-9))
        x = np.array([[30.0], [-30.0]])
        y = np.array([0, 1])
        p = evaluate.baseline(h, x, y)
        report = evaluate.metrics(y, p, p)
        self.assertAlmostEqual(report["log_loss"], h["expected_loss"])

    def test_no_fit_until_baseline_is_reproduced(self):
        for key in ("expected_right", "expected_loss"):
            h, r = fixture()
            h[key] += 1
            with patch.object(evaluate.learners, "predict") as model:
                with self.assertRaises(data.Unsupported):
                    evaluate.compare(data.validate(h, r), [])
                model.assert_not_called()

    def test_choice_depends_only_on_calibration(self):
        import numpy as np

        def predict(train, y, families, x, extra):
            self.assertEqual(len(y), 4)
            self.assertEqual(len(x), 8)
            self.assertEqual(list(y), [0, 1, 0, 1])
            return {"contrastive": np.array([0.1, 0.9] * 2 + [0.9, 0.1] * 2)}
        h, r = fixture()
        r[4]["features"]["x"] = 10
        with patch.object(evaluate.learners, "predict", predict):
            result = evaluate.compare(data.validate(h, r), [])
            self.assertEqual(result["calibration_choice"], "contrastive")
            test = result["test"]["approved"]["methods"]["contrastive"]
            self.assertEqual(test["new_errors"], 4)
            self.assertEqual(test["paired_95_pp"], [-100, -100])
            for row in r[4:8]:
                row["approved"] = False
            result = evaluate.compare(data.validate(h, r), [])
            self.assertIsNone(result["calibration_choice"])

    def test_withdrawal_during_fit_and_private_cache(self):
        valid = data.validate(*fixture())
        job = valid.meta
        with tempfile.TemporaryDirectory() as tmp, patch.object(evaluate, "compare", return_value={}) as fit:
            root = Path(tmp)
            with patch.object(data, "read", side_effect=[valid, data.Unsupported("reopened")]):
                with self.assertRaises(data.Unsupported):
                    runner.run(root, job, [], "build")
            self.assertEqual(list(root.iterdir()), [])
            with patch.object(data, "read", return_value=valid):
                self.assertEqual(runner.run(root, job, [], "build")["state"], "compared")
                self.assertEqual(runner.run(root, job, [], "build")["state"], "cached")
                self.assertEqual(fit.call_count, 2)
                self.assertEqual(runner.run(root, job, [], "revised")["state"], "compared")
            with patch.object(runner, "software", return_value="build"):
                with patch.object(data, "read", return_value=valid):
                    [entry] = runner.current_history(root, [])
                    self.assertEqual(entry["state"], "compared")
                with patch.object(data, "read", side_effect=data.Unsupported("withdrawn")):
                    [entry] = runner.current_history(root, [])
                    self.assertEqual(entry["state"], "unavailable")
                    self.assertNotIn("manifest_digest", entry)
            for path in root.iterdir():
                self.assertEqual(path.stat().st_mode & 0o777, 0o600)
                self.assertNotIn("secret-item", json.dumps(json.loads(path.read_text())))
            with patch.object(data, "read", side_effect=data.Unsupported("reopened")):
                with self.assertRaises(data.Unsupported):
                    runner.run(root, job, [], "build")
