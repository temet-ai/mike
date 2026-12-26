"""Held-out comparisons by session family. No test rows select the model."""
import math
import random
import statistics
from collections import Counter, defaultdict

from cohort import Unavailable
from reader import features, fit_head, freeze, tune

TEMPERATURES = (0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0)


def paired(tests, before, after, seed):
    differences = defaultdict(list)
    losses = Counter()
    for case, previous, candidate in zip(tests, before, after, strict=True):
        if previous is None:
            continue
        change = int(candidate == case.target) - int(previous == case.target)
        differences[case.group].append(change)
        if change == -1:
            losses[case.target] += 1
    groups = [(sum(errors), len(errors)) for errors in differences.values()]
    counts = Counter(change for errors in differences.values() for change in errors)
    n = counts.total()
    report = {"pairs": n, "missing": len(tests) - n, "groups": len(groups),
              "wins": counts[1], "losses": counts[-1], "ties": counts[0],
              "lost_by_class": losses}
    if n:
        report["gain"] = (counts[1] - counts[-1]) / n
    if len(groups) > 1:
        rng = random.Random(seed)
        draws = []
        for _ in range(2000):
            sample = rng.choices(groups, k=len(groups))
            draws.append(sum(x for x, _ in sample) / sum(n for _, n in sample))
        draws.sort()
        report["interval_95"] = [draws[49], draws[1949]]
    # A two-sided exact sign test, counting independent groups, not rows.
    wins, losses = sum(x > 0 for x, _ in groups), sum(x < 0 for x, _ in groups)
    changed = wins + losses
    if 0 < changed <= 100:
        p = sum(math.comb(changed, k) for k in range(min(wins, losses) + 1)) / 2**changed
        report["group_sign_p"] = min(1, 2 * p)
    return report


def scores(tests, predictions):
    pairs = [(row, p) for row, p in zip(tests, predictions, strict=True) if p is not None]
    correct = sum(row.target == p for row, p in pairs)
    return {"answered": len(pairs), "missing": len(tests) - len(pairs), "correct": correct,
            "accuracy": correct / len(pairs) if pairs else None}


def evaluate(logits, calibration_targets, tests, labels):
    import torch
    import torch.nn.functional as F

    if not torch.isfinite(logits).all():
        raise Unavailable("An encoder produced nonfinite scores")
    n = len(calibration_targets)
    temperature = min(TEMPERATURES, key=lambda t: F.cross_entropy(logits[:n] / t, calibration_targets).item())
    test = logits[n:] / temperature
    confidence, classes = test.softmax(1).max(1)
    answers = [labels[i] for i in classes.tolist()]
    targets = torch.tensor([labels.index(e.target) for e in tests])
    bins = []
    for j in range(5):
        idx = (confidence * 5).long().clamp(max=4) == j
        if idx.any():
            bins.append({"from": j / 5, "n": int(idx.sum()),
                         "confidence": float(confidence[idx].mean()),
                         "accuracy": float((classes[idx] == targets[idx]).float().mean())})
    return answers, {**scores(tests, answers), "temperature": temperature,
                     "validation_loss": F.cross_entropy(logits[:n] / temperature, calibration_targets).item(),
                     "log_loss": F.cross_entropy(test, targets).item(), "calibration": bins}


def curve(x, train, calibration, y, labels, minimum):
    # The smaller refit holds out entire later groups. Both points are read on
    # calibration only. No hyperparameters are picked from the test week.
    groups = list(dict.fromkeys(e.group for e in train))
    points = []
    for size in sorted({len(groups) // 2, len(groups)}):
        names = set(groups[:size])
        idx = [i for i, e in enumerate(train) if e.group in names]
        counts = Counter(train[i].target for i in idx)
        if len(counts) < len(labels) or min(counts.values()) < minimum:
            continue
        head = fit_head(x[idx], y[idx], len(labels))
        scores = head(features(x[len(train):len(train) + len(calibration)])).argmax(1)
        correct = sum(labels[p] == e.target for p, e in zip(scores.tolist(), calibration, strict=True))
        points.append({"groups": size, "examples": len(idx),
                       "calibration_correct": correct, "calibration_n": len(calibration)})
    return points


def planning_sample(validation, before, after, gain, protected):
    """Approximate independent-group counts. These cannot activate a model."""
    by_family = defaultdict(list)
    by_class = defaultdict(set)
    for row, baseline, candidate in zip(validation, before, after, strict=True):
        by_family[row.group].append(int(candidate == row.target) - int(baseline == row.target))
        if protected is None or row.target in protected:
            by_class[row.target].add(row.group)
    differences = [statistics.mean(values) for values in by_family.values()]
    report = {"calibration_groups": len(differences), "gain_to_detect": gain,
              "observed_mean_difference": statistics.mean(differences)}
    if len(differences) > 1 and gain > 0:
        variance = statistics.variance(differences)
        if variance > 0:
            # Two-sided 95% interval and 80% power under a normal approximation.
            report["paired_groups"] = math.ceil((1.96 + 0.84) ** 2 * variance / gain ** 2)
    if by_class:
        # A conservative ±10 percentage-point interval on a protected error rate.
        rarest = min(map(len, by_class.values()))
        report["rarest_class_groups"] = rarest
        report["groups_for_precision"] = math.ceil(1.96 ** 2 * 0.25 / 0.1 ** 2 * len(differences) / rarest)
    return report


def experiment(examples, model, seed, minimum, budget, policy=None, artifacts=None, candidate=None):
    import torch

    torch.set_num_threads(1)
    torch.use_deterministic_algorithms(True)
    torch.manual_seed(seed)
    train = [r for r in examples if r.part == "train"]
    calibration = [r for r in examples if r.part == "calibration"]
    tests = [r for r in examples if r.part == "test"]
    labels = sorted({row.target for row in train})
    y = torch.tensor([labels.index(e.target) for e in train])
    cy = torch.tensor([labels.index(e.target) for e in calibration])
    n = len(train)
    common = Counter(e.target for e in train).most_common(1)[0][0]
    predictions = {"majority": [common] * len(tests), "recorded": [e.incumbent for e in tests]}
    from cohort import digest
    for model_name in sorted({name for e in tests for name in e.replays or {}}):
        predictions["replayed_" + digest(model_name)] = [(e.replays or {}).get(model_name) for e in tests]
    baselines = list(predictions)
    metrics = {name: scores(tests, answers) for name, answers in predictions.items()}

    validation = {}
    probabilities = {}

    def assess(name, logits, head, adapter=None):
        if artifacts is not None:
            # Snapshot the frozen probe before tuning updates its weights.
            tensors = {**head.state_dict(), **(adapter or {})}
            artifacts[name] = {k: t.detach().cpu().contiguous().clone() for k, t in tensors.items()}
        validation[name] = [labels[i] for i in logits[:len(calibration)].argmax(1).tolist()]
        predictions[name], metrics[name] = evaluate(logits.detach(), cy, tests, labels)
        if candidate is not None:
            scaled = logits.detach().double() / metrics[name]["temperature"]
            probabilities[name] = scaled.softmax(1).tolist()

    def probe(name, x):
        budget()
        head = fit_head(x[:n], y, len(labels))
        assess(name, head(features(x[n:])), head)
        metrics[name]["learning_curve"] = curve(x, train, calibration, y, labels, minimum)
        return head

    ordered = train + calibration + tests
    if all(e.vector is not None for e in ordered):
        probe("stored", torch.tensor([e.vector for e in ordered], dtype=torch.float32))
    # Computing a feature with a frozen base cannot teach it a label. Never
    # attach the adapter until all frozen predictions have been captured.
    head = probe("frozen", freeze(model, ordered, budget))
    parameters = tune(model, head, train, y, budget)
    assess("tuned", head(features(freeze(model, calibration + tests, budget))), head, parameters)
    metrics["tuned"]["adapter_parameters"] = sum(p.numel() for p in parameters.values())
    comparisons = {}
    for name, answers in predictions.items():
        if name in baselines:
            continue
        for baseline in (*baselines, "stored", "frozen"):
            if baseline not in predictions or name == baseline or (name == "stored" and baseline == "frozen"):
                continue
            key = f"{name}_vs_{baseline}"
            comparisons[key] = paired(tests, predictions[baseline], answers, seed)
    # Prefer a cheaper reader on a tie. Test outcomes have no part in this choice.
    chosen = min(validation, key=lambda name: metrics[name]["validation_loss"])
    if candidate is not None:
        for row, values in zip(calibration + tests, probabilities[chosen], strict=True):
            candidate[row.id] = dict(zip(labels, values, strict=True))
    report = {"scores": metrics, "comparisons": comparisons, "validation_winner": chosen,
              "classes": labels}
    if any(e.chance < 1.0 for e in ordered):
        report["exploration"] = exploration(tests, predictions)
    if policy:
        report["planning_tuned_vs_frozen"] = planning_sample(
            calibration, validation["frozen"], validation["tuned"], policy["min_gain"], policy["protected"])
    return report


def exploration(tests, predictions):
    report = {}
    for arm, indices in [("drawn", [i for i, row in enumerate(tests) if row.chance < 1.0]),
                         ("natural", [i for i, row in enumerate(tests) if row.chance == 1.0])]:
        report[arm] = {name: scores([tests[i] for i in indices], [answers[i] for i in indices])
                       for name, answers in predictions.items()}
    for floor in (0.0, 0.02, 0.1):
        weights = [1 / max(row.chance, floor) for row in tests]
        report[f"weighted_floor_{floor}"] = {
            "effective_rows": sum(weights) ** 2 / sum(w ** 2 for w in weights),
            "accuracy": {
                name: sum(w for row, y, w in zip(tests, answers, weights, strict=True)
                          if row.target == y) / sum(weights)
                for name, answers in predictions.items() if all(y is not None for y in answers)
            },
        }
    return report
