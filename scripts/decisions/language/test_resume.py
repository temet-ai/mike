"""All checkpoint tests use invented, tiny CPU fixtures and private temporary state."""
import os
from unittest.mock import patch

import artifacts
import cohort
import compare
import reader
import resume
import test_verified
from cohort import Unavailable
from test_replay import fixture_examples


def report():
    return {"id": 611, "manifest_digest": "b" * 64, "evidence_digest": "c" * 64,
            "base_digest": "a" * 64, "tokenized_digest": "d" * 64, "max_tokens": 100,
            "code_digest": artifacts.code_digest()}


def pending(**kwargs):
    return resume.Pending(dict(report(), **kwargs), lambda *_: None)


class Interrupted(test_verified.PrivateState):
    def test_same_predictions_parameters_and_metrics_on_resume(self):
        import torch
        from transformers import Qwen3Config, Qwen3Model

        torch.manual_seed(11)
        base = self.state / "tiny"
        Qwen3Model(Qwen3Config(vocab_size=64, hidden_size=16, intermediate_size=32, num_hidden_layers=1,
                               num_attention_heads=2, num_key_value_heads=1, head_dim=8,
                               use_cache=False)).save_pretrained(base)

        def fit(checkpoint=None):
            readers, predictions = {}, {}
            metrics = compare.experiment(fixture_examples(), reader.load_base(base), 718, 2, lambda: None,
                                         artifacts=readers, candidate=predictions, pending=checkpoint)
            return metrics, predictions, readers

        original = reader.state

        def pause_after(limit):
            seen = 0

            def state(model, case):
                nonlocal seen
                if seen == limit:
                    raise Unavailable("paused")
                seen += 1
                return original(model, case)

            return patch.object(reader, "state", state)

        with patch.object(reader, "BATCH", 3):
            metrics, predictions, readers = fit()
            first = pending()
            with pause_after(5), self.assertRaisesRegex(Unavailable, "paused"):
                fit(first)
            self.assertEqual(first.counts["frozen"]["done"], 5)
            second = pending()
            with pause_after(7 + 4), self.assertRaisesRegex(Unavailable, "paused"):
                fit(second)
            self.assertEqual(second.counts["frozen"]["reused"], 5)
            self.assertEqual(second.counts["train"]["done"], 3)
            third = pending()
            with pause_after(5 + 1), self.assertRaisesRegex(Unavailable, "paused"):
                fit(third)
            self.assertEqual(third.counts["train"]["reused"], 3)
            self.assertEqual(third.counts["tuned"]["done"], 1)
            final = pending()
            actual, probabilities, weights = fit(final)
        self.assertEqual(final.counts["tuned"]["reused"], 1)
        self.assertEqual(final.counts["train"]["reused"], 8)
        self.assertEqual(actual, metrics)
        self.assertEqual(predictions, probabilities)
        for name, model in readers.items():
            for key, value in model.items():
                self.assertTrue(torch.equal(weights[name][key], value), (name, key))

    def test_verified_worker_discards_scratch_manual_never_creates_it(self):
        def fit(**args):
            return test_verified.BenchmarkTest.fit(self, test_verified.partial(2, 5), **args)

        original = reader.state
        calls = 0

        def pause(model, case):
            nonlocal calls
            if calls == 3:
                raise Unavailable("paused")
            calls += 1
            return original(model, case)

        with patch.object(reader, "state", pause), self.assertRaisesRegex(Unavailable, "paused"):
            fit()
        self.assertFalse(resume.folder().exists())
        calls = 0
        with patch.object(reader, "state", pause), self.assertRaisesRegex(Unavailable, "paused"):
            fit(run_on="selected")
        [path] = resume.folder().iterdir()
        self.assertEqual(path.stat().st_mode & 0o777, 0o700)
        for item in path.iterdir():
            self.assertEqual(item.stat().st_mode & 0o777, 0o600)
            self.assertNotIn(b"fix this", item.read_bytes())
        result = fit(run_on="selected")
        self.assertEqual(result["checkpoint"]["frozen"]["reused"], 3)
        self.assertEqual(result["status"], "compared")
        self.assertNotIn("artifact_digest", result)
        self.assertEqual(list(resume.folder().iterdir()), [])
        self.assertFalse((resume.folder().parent / "artifacts").exists())

    def test_settings_changes_discard_old_fit(self):
        import torch

        for field in ("evidence_digest", "base_digest", "tokenized_digest", "projection_digest", "max_tokens"):
            with self.subTest(field=field):
                state = pending()
                state.write("training", {"x": torch.ones(1)})
                current = pending(**{field: "f" * 64})
                self.assertIsNone(current.read("training"))
                self.assertFalse(state.path.exists())

    def test_new_manifest_withdrawal_expiration_and_reader_upgrade(self):
        key = cohort.digest([1, 2])
        with patch.object(cohort, "query", return_value=[report()]) as jobs:
            for what in ("withdrawal", "newer", "expired", "upgrade"):
                with self.subTest(what=what):
                    state = pending(evidence_digest=key)
                    jobs.return_value = [report()]
                    with patch.object(cohort, "read_run", return_value=(1, 2)) as read:
                        resume.prune()
                        self.assertTrue(state.path.exists())
                        if what == "withdrawal":
                            read.return_value = (1, 3)
                        if what == "newer":
                            jobs.return_value[0]["id"] += 1
                        if what == "expired":
                            os.utime(state.path, (0, 0))
                        if what == "upgrade":
                            jobs.return_value[0]["manifest_digest"] = "d" * 64
                        resume.prune()
                        self.assertFalse(state.path.exists())

    def test_corrupt_or_misplaced_tensors_fail_closed(self):
        import torch

        for damage in ("truncate", "replace", "public"):
            with self.subTest(damage=damage):
                state = pending()
                state.write("frozen-0", {"features": torch.ones(1, 2)})
                path = state.path / "frozen-0"
                if damage == "truncate":
                    path.write_bytes(path.read_bytes()[:-1])
                if damage == "replace":
                    path = path.rename(state.path / "tuned-0")
                if damage == "public":
                    path.chmod(0o644)
                with self.assertRaisesRegex(Unavailable, "Invalid checkpoint"):
                    state.read(path.name)
                self.assertFalse(state.path.exists())

    def test_pause_before_a_cached_read_and_in_a_long_forward(self):
        import torch

        paused = self.state / "paused"
        progress = resume.Pending(report(), reader.Budget(60, paused))
        with patch("reader.free_bytes", return_value=32 << 30):
            progress.write("frozen-0", {"features": torch.ones(1, 2)})
            paused.touch()
            with self.assertRaisesRegex(Unavailable, "paused"):
                progress.read("frozen-0")
            paused.unlink()
            self.assertEqual(progress.read("frozen-0")["features"].shape, (1, 2))

            class Pause(torch.nn.Module):
                def forward(self, x):
                    paused.touch()
                    return x

            layers = torch.nn.Sequential(Pause(), torch.nn.Identity())
            from types import SimpleNamespace
            reader.watch_layers(SimpleNamespace(layers=layers), progress.budget)
            with self.assertRaisesRegex(Unavailable, "paused"):
                layers(torch.ones(1, 2))

    def test_bounded_slots_and_orphans(self):
        for i in range(resume.MAX_JOBS + 1):
            entry = pending(id=i)
        self.assertEqual(len(list(entry.path.parent.iterdir())), resume.MAX_JOBS)
        orphan = entry.path / "unsaved.partial"
        orphan.touch()
        list(resume.directories(entry.path.parent))
        self.assertFalse(orphan.exists())
        entry.path.chmod(0o755)
        with self.assertRaisesRegex(Unavailable, "private"):
            pending(id=i)

    def test_changed_evidence_during_fit_discards_every_stage(self):
        import replay
        import verified

        def changed(*args):
            raise verified.Changed("Evidence changed during benchmark")

        with patch.object(replay, "fit", side_effect=changed), self.assertRaises(verified.Changed):
            test_verified.BenchmarkTest.fit(self, test_verified.partial(2, 5), run_on="selected")
        self.assertEqual(list(resume.folder().iterdir()), [])
