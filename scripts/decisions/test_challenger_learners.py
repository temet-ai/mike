"""Deterministic numeric fixtures for the optional local training environment."""
from importlib.util import find_spec
import math
import unittest

from challengers.learners import MAX_AUXILIARY, MAX_COLUMNS, MAX_ROWS, predict


@unittest.skipUnless(find_spec("numpy"), "Numeric challengers require NumPy")
class TrainingInputs(unittest.TestCase):
    def test_fails_closed_before_training(self):
        import numpy as np

        x = np.ones((2, 2))
        y = [0, 1]
        groups = ["a", "b"]
        for args in [
            (x, y, groups, x[:, :1]),
            (x, [0, -1], groups, x),
            (x, y, ["a", None], x),
            (x, y, ["a"], x),
            (x * np.nan, y, groups, x),
            (x, y, groups, x * np.inf),
            (x, y, groups, x, [(x[:, :1], y, groups)]),
            (x, y, groups, x, [(x, y, groups)] * (MAX_AUXILIARY + 1)),
            (x, y, groups, np.ones((MAX_ROWS + 1, 2))),
            (np.ones((2, MAX_COLUMNS + 1)), y, groups, x),
        ]:
            with self.assertRaises(ValueError):
                predict(*args)
        self.assertEqual(predict(x, [1, 1], groups, x), {})
        self.assertEqual(predict(x, y, groups, x[:0]), {})


@unittest.skipUnless(all(find_spec(m) for m in ("numpy", "torch", "sklearn")),
                     "Use the local language worker environment for training tests")
class TrainingTests(unittest.TestCase):
    @staticmethod
    def example():
        import numpy as np

        rng = np.random.default_rng(11)
        x = rng.uniform(-1, 1, (256, 4)).astype(np.float32)
        y = (x[:, 0] > 0).astype(np.int64)
        families = [f"group-{i // 2}" for i in range(len(x))]
        evaluation = np.eye(4, dtype=np.float32)
        evaluation[1] = -evaluation[0]
        return x, y, families, evaluation

    def test_independent_pairs_and_hardest_negative(self):
        import torch
        from challengers.neural import pair_loss

        x = torch.tensor([[1., 0], [1., 0], [-1., 0], [1., 0]])
        y = torch.tensor([1, 1, 0, 0])
        self.assertIsNone(pair_loss(x, y, torch.tensor([0, 0, 1, 1])))
        self.assertIsNone(pair_loss(x, torch.ones(4), torch.arange(4)))
        # The first anchor's nearest contrary is its sibling, so it must
        # choose the more distant negative. The second anchor can use either.
        loss = pair_loss(x, y, torch.tensor([0, 1, 2, 0]))
        expected = sum(math.log1p(math.exp(d / 0.15)) for d in (-2, 0, 0, 2)) / 4
        self.assertAlmostEqual(loss.item(), expected, places=5)

    def test_training_is_independent_of_evaluation_rows_and_optional_arms(self):
        import numpy as np
        import torch

        x, y, g, test = self.example()
        # Auxiliary questions can be known on different subsets of rows.
        related = [(x[:128], 1 - y[:128], g[:128]), (x[128:], y[128:], g[128:])]
        prior = torch.random.get_rng_state()
        threads = torch.get_num_threads()
        first = predict(x, y, g, test, related)
        self.assertTrue(torch.equal(prior, torch.random.get_rng_state()))
        self.assertEqual(torch.get_num_threads(), threads)
        self.assertEqual(set(first), {"boosted_trees", "mlp", "contrastive", "multitask"})
        again = predict(x, y, g, test, related)
        other = predict(x, y, g, np.vstack([test, test * 100]), related)
        for name, p in first.items():
            self.assertEqual(p.shape, (len(test),))
            self.assertTrue(((0 <= p) & (p <= 1)).all())
            self.assertGreater(p[0], p[1], name)
            np.testing.assert_array_equal(p, again[name])
            np.testing.assert_allclose(p, other[name][:len(test)], rtol=1e-5, atol=1e-6)
        ordinary = predict(x, y, g, test)
        self.assertEqual(set(ordinary), {"boosted_trees", "mlp", "contrastive"})
        for name in ordinary:
            np.testing.assert_array_equal(ordinary[name], first[name])
        for name in ("contrastive", "multitask"):
            self.assertFalse(np.array_equal(first["mlp"], first[name]))

    def test_unsupported_arms_cannot_claim_a_fit(self):
        import numpy as np

        x, y, _, test = self.example()
        g = [str(label) for label in y]
        output = predict(x, y, g, test, [(x, y, g), (x, np.zeros_like(y), g)])
        self.assertEqual(set(output), {"boosted_trees", "mlp"})


if __name__ == "__main__":
    unittest.main()
