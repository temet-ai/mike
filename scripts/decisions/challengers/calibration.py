"""Fit one temperature per binary challenger. For offline reports only."""

MIN_PROBABILITY = 1e-9
# The production trainer picks the saved model's temperature from these same
# steps (`with_temperature` in learning/fit.rs), so neither side gets a finer fit.
BASE = 1.1
STEPS = range(-10, 21)
MIN_FAMILIES = 2


def supported(y, families):
    """Both answers must come from at least two independent work families."""
    return all(len({f for f, label in zip(families, y, strict=True) if label == answer})
               >= MIN_FAMILIES for answer in (0, 1))


def logits(p):
    import numpy as np

    # A 32-bit sigmoid can round to exactly 0 or 1. Use the loss floor there.
    p = np.clip(np.asarray(p, dtype=np.float64), MIN_PROBABILITY, 1 - MIN_PROBABILITY)
    return np.log(p) - np.log1p(-p)


def fit(p, y):
    """Return the temperature with the lowest mean log loss on these rows.

    A tie goes to the temperature nearest 1, which changes the least.
    """
    import numpy as np

    margin = np.where(np.asarray(y) == 1, 1, -1) * logits(p)
    ceiling = -np.log(MIN_PROBABILITY)

    def loss(step):
        return float(np.minimum(np.logaddexp(0, -margin / BASE ** step), ceiling).mean())

    return BASE ** min(STEPS, key=lambda step: (loss(step), abs(step)))


def at_limit(temperature):
    return temperature in (BASE ** STEPS[0], BASE ** STEPS[-1])


def scale(p, temperature):
    """Soften or sharpen P(yes) with every answer at the 0.5 cutoff unchanged."""
    import numpy as np

    p = np.asarray(p)
    if temperature == 1:
        return p
    scaled = np.exp(-np.logaddexp(0, -logits(p) / temperature))
    # Rounding can move a value just above 0.5 onto it, which would turn a yes into a no.
    return np.where(p > 0.5, np.maximum(scaled, np.nextafter(0.5, 1)), np.minimum(scaled, 0.5))
