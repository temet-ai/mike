"""Read-only questions to mike's capture database, as the role that may only select."""
import json
import os
import pathlib
import re
import shlex
import subprocess

SETTINGS = "-c statement_timeout=5000 -c lock_timeout=2000 -c default_transaction_read_only=on"
PSQL = ["docker", "exec", "-i", "-e", f"PGOPTIONS={SETTINGS}", "armitage-pg",
        "psql", "-U", "mike_adhoc", "-d", "claude_proxy"]
ALWAYS = ["-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-f", "-"]
OPENING = ("SET statement_timeout = '5s'; SET lock_timeout = '2s'; SET default_transaction_read_only = on;\n"
           "SET standard_conforming_strings = on; SET timezone = 'UTC';\n")
# Which old lesson decisions mike surely kept back, on a mike that knows it.
PAST_HOLDS = r"""SELECT to_regclass('decisions.past_lesson_holds') IS NOT NULL AS there \gset
\if :there
\set past_holds 'SELECT h.item_id, h.turn_id FROM decisions.past_lesson_holds h'
\else
\set past_holds 'SELECT NULL::bigint, NULL::bigint WHERE false'
\endif
"""
AUDIENCE_TURNS = r"""SELECT to_regclass('decisions.audience_source_turns') IS NOT NULL AS has_audience_links \gset
\if :has_audience_links
\set audience_turns 'SELECT item_id, session_id, turn_id, record_id FROM decisions.audience_source_turns'
\else
\set audience_turns 'SELECT NULL::bigint AS item_id, NULL::bigint AS session_id, NULL::bigint AS turn_id, NULL::bigint AS record_id WHERE false'
\endif
"""
QUERIES = pathlib.Path(__file__).parent
PLACE = re.compile(r"\$\(([a-z_]+)\)")


class Unreadable(Exception):
    pass


def literal(value):
    """SQL for a value. Text goes in as hex digits, so nothing a caller types is ever read as SQL."""
    if value is None:
        return "NULL"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return f"({int(value)})"
    if isinstance(value, str):
        return f"convert_from(decode('{value.encode().hex()}', 'hex'), 'UTF8')"
    return literal(json.dumps(value)) + "::jsonb"


def bind(sql, values):
    used = set()

    def put(place):
        used.add(place[1])
        return literal(values[place[1]])

    bound = PLACE.sub(put, sql)
    if used != set(values):
        raise ValueError(f"values that the query does not use: {sorted(set(values) - used)}")
    return bound


def command():
    other = os.environ.get("MIKE_OBSERVE_PSQL")
    return (shlex.split(other) if other else PSQL) + ALWAYS


def ask(name, **values):
    """The rows of observing/<name>.sql, each one JSON object."""
    return run(name, bind((QUERIES / f"{name}.sql").read_text(), values))


def run(name, sql):
    opening = OPENING + PAST_HOLDS
    if ":audience_turns" in sql:
        opening += AUDIENCE_TURNS
    try:
        done = subprocess.run(command(), input=opening + sql, text=True, capture_output=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise Unreadable(f"the capture database cannot be asked: {type(error).__name__}") from None
    if done.returncode:
        faults = [line for line in done.stderr.splitlines() if "ERROR" in line or "FATAL" in line or "rror" in line]
        raise Unreadable(f"{name}: {(faults or done.stderr.splitlines() or ['psql failed'])[0][:300]}")
    return [json.loads(line) for line in done.stdout.splitlines() if line]
