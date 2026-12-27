"""Bounded, in-memory challengers for binary questions on Mike's numeric inputs."""

MAX_ROWS = 8192
MAX_COLUMNS = 4096
MAX_AUXILIARY = 3


def _matrix(x, width):
    import numpy as np

    values = np.asarray(x, dtype=np.float32, order="C")
    if (values.ndim != 2 or not 0 < width <= MAX_COLUMNS or values.shape[1] != width
            or len(values) > MAX_ROWS or not np.isfinite(values).all()):
        raise ValueError("Expected a finite, bounded feature matrix with matching columns")
    return values


def _task(x, y, groups, width):
    import numpy as np

    values = _matrix(x, width)
    labels = np.asarray(y)
    if labels.shape != (len(values),) or not np.isin(labels, (0, 1)).all():
        raise ValueError("Expected a binary label for every training row")
    if len(groups) != len(values) or any(g is None or g == "" for g in groups):
        raise ValueError("Expected a family for every training row")
    indices = {}
    family = np.array([indices.setdefault(g, len(indices)) for g in groups], dtype=np.int64)
    return values, labels.astype(np.float32), family


def _supported(task):
    _, y, family = task
    return all(len(set(family[y == label])) >= 2 for label in (0, 1))


def predict(train_x, train_y, groups, evaluate_x, auxiliary=(), *, seed=718):
    """Fit each arm from scratch and return P(yes) in the supplied evaluation order.

    The caller checks chronology and family exclusion across questions. Each
    auxiliary triple contains labelled training rows for one related question,
    projected onto the same columns. No missing target is filled with a zero.
    """
    import numpy as np

    x = np.asarray(train_x)
    if x.ndim != 2:
        raise ValueError("Expected a training matrix")
    width = x.shape[1]
    main = _task(x, train_y, groups, width)
    evaluation = _matrix(evaluate_x, width)
    if len(auxiliary) > MAX_AUXILIARY:
        raise ValueError("Too many auxiliary questions")
    related = [_task(*task, width) for task in auxiliary]
    if not len(evaluation) or len(set(main[1])) < 2:
        return {}

    from sklearn.ensemble import HistGradientBoostingClassifier
    from threadpoolctl import threadpool_limits
    from . import neural

    with threadpool_limits(limits=1), neural.single_thread():
        trees = HistGradientBoostingClassifier(
            max_depth=3, max_iter=100, learning_rate=0.08,
            l2_regularization=1, early_stopping=False, random_state=seed,
        ).fit(main[0], main[1])
        models = neural.fit(main, [t for t in related if _supported(t)],
                            seed, _supported(main))
        scores = {"boosted_trees": trees.predict_proba(evaluation)[:, 1]}
        scores.update(neural.probabilities(models, evaluation))
    for p in scores.values():
        if p.shape != (len(evaluation),) or not np.isfinite(p).all() or ((p < 0) | (p > 1)).any():
            raise ArithmeticError("Invalid challenger probabilities")
    return scores
