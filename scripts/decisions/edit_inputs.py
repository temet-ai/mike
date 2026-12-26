"""Feed masked edits to Mike's local trainer without connecting it to a database."""
import json
import sys
from datetime import datetime, timezone
from pathlib import Path

from edit_replay import examples


NAMES = ("present", "recency", "activity", "path", "folder", "edited", "same", "near")


def stamp(seconds):
    return datetime.fromtimestamp(seconds, timezone.utc).isoformat()


def inputs(rows):
    for number, row in enumerate(rows, start=1):
        candidates = [str(i) for i in range(len(row.features) - 1)] + ["unknown"]
        features = {f"opt/{key}/{name}": float(value)
                    for key, values in zip(candidates, row.features, strict=True)
                    for name, value in zip(NAMES, values, strict=True)}
        features["opt/unknown/absent"] = 1.0
        yield dict(id=number, family=row.family, at=stamp(row.at), known=stamp(row.known),
                   features=features, target=candidates[row.target], path_rule=candidates[row.path_rule])


if __name__ == "__main__":
    snapshot = json.loads(Path(sys.argv[1]).read_bytes())
    for example in inputs(examples(snapshot["events"])):
        print(json.dumps(example, allow_nan=False))
