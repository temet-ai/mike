"""Controlled checks for the offline temperature comparison. No live evidence."""
from importlib.util import find_spec
import json
import math
import unittest
from unittest.mock import patch

from challengers import calibration, data, evaluate
from test_challengers import fixture


def sigmoid(z):
    return 1 / (1 + math.exp(-z))


@unittest.skipUnless(find_spec("numpy"), "NumPy required for numeric comparisons")
class Temperature(unittest.TestCase):
    @staticmethod
    def distorted(step):
        """Ten rows per level whose answers match the undistorted chance exactly."""
        import numpy as np

        p, y = [], []
        for tenths in (1, 2, 3, 4, 6, 7, 8, 9):
            z = math.log(tenths / (10 - tenths))
            p += [sigmoid(z * calibration.BASE ** step)] * 10
            y += [1] * tenths + [0] * (10 - tenths)
        return np.array(p), np.array(y)

    def test_recovers_a_known_distortion_in_either_direction(self):
        for step in (-6, 0, 9):
            with self.subTest(step=step):
                p, y = self.distorted(step)
                temperature = calibration.fit(p, y)
                self.assertAlmostEqual(temperature, calibration.BASE ** step)
                self.assertFalse(calibration.at_limit(temperature))
                self.assertAlmostEqual(calibration.scale(p, temperature)[0], 0.1)

    def test_temperature_is_bounded_for_saturated_probabilities(self):
        import numpy as np

        p = np.array([0, 1, 0, 1], dtype=np.float32)
        for y, limit in (([0, 1, 0, 1], -10), ([1, 0, 0, 1], 20)):
            with self.subTest(y=y):
                temperature = calibration.fit(p, np.array(y))
                self.assertEqual(temperature, calibration.BASE ** limit)
                self.assertTrue(calibration.at_limit(temperature))
                scaled = calibration.scale(p, temperature)
                self.assertTrue(np.isfinite(scaled).all())
                self.assertEqual((scaled > 0.5).tolist(), [False, True, False, True])
                self.assertTrue(math.isfinite(evaluate.metrics(np.array(y), scaled, p)["log_loss"]))

    def test_tie_leaves_the_probabilities_alone(self):
        import numpy as np

        p = np.full(4, 0.5, dtype=np.float32)
        temperature = calibration.fit(p, np.array([0, 1, 1, 1]))
        self.assertEqual(temperature, 1)
        np.testing.assert_array_equal(calibration.scale(p, temperature), p)

    def test_every_step_keeps_decisions_and_order(self):
        import numpy as np

        near = [np.nextafter(0.5, 0), 0.5, np.nextafter(0.5, 1)]
        exact = np.array([0, 1e-30, 1e-9, 0.2, *near, 0.8, 1 - 1e-9, 1])
        for p in (exact, exact.astype(np.float32)):
            for step in calibration.STEPS:
                scaled = calibration.scale(p, calibration.BASE ** step)
                np.testing.assert_array_equal(scaled > 0.5, p > 0.5)
                self.assertTrue((np.diff(scaled) >= 0).all())
                self.assertEqual(scaled[5], 0.5)

    def test_support_needs_two_families_for_each_answer(self):
        self.assertTrue(calibration.supported([0, 1, 0, 1], ["a", "a", "b", "b"]))
        self.assertFalse(calibration.supported([0, 0, 1, 1], ["a", "a", "b", "c"]))
        self.assertFalse(calibration.supported([1, 1], ["a", "b"]))


@unittest.skipUnless(find_spec("numpy"), "NumPy required for numeric comparisons")
class Report(unittest.TestCase):
    CAL = [0.02, 0.98, 0.98, 0.98]
    TEST = [0.02, 0.98, 0.98, 0.98]

    @staticmethod
    def compare(rows, head, cal=CAL, test=TEST):
        import numpy as np

        scores = {"multitask": np.array([*cal, *test], dtype=np.float32)}
        with patch.object(evaluate.learners, "predict", return_value=scores):
            result = evaluate.compare(data.validate(head, rows), [])
        result.pop("fit_and_predict_seconds")
        return json.loads(json.dumps(result, allow_nan=False))

    def test_reports_raw_scaled_and_saved_loss_on_both_populations(self):
        import numpy as np

        head, rows = fixture()
        for row in rows[8:10]:
            row["approved"] = False
        result = self.compare(rows, head)
        fitted = result["temperature_scaling"]["methods"]
        self.assertEqual(set(fitted), {"multitask"})
        temperature = fitted["multitask"]["temperature"]
        self.assertGreater(temperature, 1)
        y = np.array([0, 1, 0, 1])
        p = calibration.scale(np.array(self.TEST, dtype=np.float32), temperature)
        each = -np.log(np.where(y == 1, p, 1 - p))
        losses = fitted["multitask"]["log_loss"]
        for population, expected in (("all", each.mean()), ("approved", each[2:].mean())):
            with self.subTest(population=population):
                loss, methods = losses["test"][population], result["test"][population]["methods"]
                self.assertAlmostEqual(loss["scaled"], expected)
                self.assertEqual(loss["raw"], methods["multitask"]["log_loss"])
                self.assertEqual(loss["saved"], methods["saved"]["log_loss"])
        self.assertLess(losses["calibration"]["all"]["scaled"], losses["calibration"]["all"]["raw"])

    def test_temperature_ignores_held_out_answers_and_scores(self):
        head, rows = fixture()
        first = self.compare(rows, head)
        flipped = [dict(r, target="false" if r["target"] == "true" else "true")
                   if r["part"] == "test" else r for r in rows]
        wrong = dict(head, expected_right=0, expected_loss=math.log1p(math.e))
        second = self.compare(flipped, wrong, test=[0.9, 0.1, 0.6, 0.4])
        a, b = (r["temperature_scaling"]["methods"]["multitask"] for r in (first, second))
        self.assertEqual(a["temperature"], b["temperature"])
        self.assertEqual(a["log_loss"]["calibration"], b["log_loss"]["calibration"])
        self.assertNotEqual(a["log_loss"]["test"], b["log_loss"]["test"])

    def test_other_results_and_the_nomination_do_not_change(self):
        head, rows = fixture()
        fitted = self.compare(rows, head)
        with patch.object(evaluate.confidence, "supported", return_value=False):
            declined = self.compare(rows, head)
        self.assertEqual(fitted.pop("temperature_scaling")["state"], "fitted")
        self.assertEqual(declined.pop("temperature_scaling")["state"], "declined")
        self.assertEqual(fitted, declined)

    def test_no_temperature_without_independent_calibration(self):
        head, rows = fixture()
        rows[7]["target"] = "false"
        result = self.compare(rows, head)
        self.assertEqual(result["temperature_scaling"]["state"], "declined")
        self.assertNotIn("methods", result["temperature_scaling"])
        self.assertEqual(result["test"]["all"]["cases"], 4)

    def test_missing_approved_cases_have_no_loss(self):
        head, rows = fixture()
        result = self.compare([dict(r, approved=False) for r in rows], head)
        losses = result["temperature_scaling"]["methods"]["multitask"]["log_loss"]
        self.assertIsNone(losses["test"]["approved"])
        self.assertIsNotNone(losses["test"]["all"])


if __name__ == "__main__":
    unittest.main()
