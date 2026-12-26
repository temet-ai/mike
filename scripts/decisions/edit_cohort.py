"""Read the prior tool history for each verified file edit. No command or tool input leaves Postgres."""
import csv
import io
import os
import subprocess
from datetime import timedelta
from pathlib import Path

BASE = Path(__file__).parent


def query(name, **params):
    args = ["docker", "exec", "-i", "-e",
            "PGOPTIONS=-c default_transaction_read_only=on -c statement_timeout=5000 -c lock_timeout=2000",
            "armitage-pg", "psql", "-U", "mike_adhoc", "-d", "claude_proxy", "-X", "--csv",
            "-v", "ON_ERROR_STOP=1"]
    for k, v in params.items():
        args.extend(["-v", f"{k}={v}"])
    out = subprocess.run(args, input=(BASE / f"{name}.sql").read_text(), text=True,
                         stdout=subprocess.PIPE, check=True)
    return csv.DictReader(io.StringIO(out.stdout))


def collect(project, start, cutoff):
    groups = {x["id"]: x["root"] for x in query("edit_groups") if x["reserved"] == "f"}
    rows = []
    while start < cutoff:
        end = min(start + timedelta(days=1), cutoff)
        for event in query("edit_history", project=project, start=start.isoformat(),
                           end=end.isoformat(), cutoff=cutoff.isoformat()):
            root = groups.get(event["session_id"])
            if root:
                event["family"] = root
                rows.append(event)
        start = end
    return rows


if __name__ == "__main__":
    import argparse
    import json
    from datetime import datetime
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project")
    parser.add_argument("start", type=datetime.fromisoformat)
    parser.add_argument("cutoff", type=datetime.fromisoformat)
    parser.add_argument("destination")
    a = parser.parse_args()
    if not a.start.tzinfo or not a.cutoff.tzinfo or a.start >= a.cutoff:
        parser.error("use an increasing time range with UTC offsets")
    events = collect(a.project, a.start, a.cutoff)
    with os.fdopen(os.open(a.destination, os.O_CREAT | os.O_WRONLY | os.O_EXCL, 0o600), "w") as output:
        json.dump({"start": a.start.timestamp(), "cutoff": a.cutoff.timestamp(), "events": events}, output)
    print(len(events), "confirmed events")
