"""Step 0: analyze the diff and decide which doc categories need updating."""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
import client
import git_util
import obligations

_SYSTEM = """You are a code change classifier for temet-proxy, a Rust reverse proxy for Claude API traffic.
Given a git diff, decide which documentation categories need updating.
Return ONLY valid JSON — no markdown fences, no prose."""

_REQUIRED_KEYS = {"summary", "architecture", "schema", "guides", "ui_help"}

# A malformed analysis must never abort the run or trigger a doc write — treat
# it the same as a legitimate "nothing affected" classification.
_FALLBACK_ANALYSIS = {
    "summary": "docs-agent: analysis response was unparseable — no docs updated",
    "architecture": False,
    "schema": False,
    "guides": False,
    "ui_help": False,
}


_CATEGORY_QUESTIONS = {
    "architecture": (
        "Does this change alter system design, port layout, data flows, component "
        "responsibilities, or MCP tool count or shape, so that the architecture documentation "
        "needs updating?"
    ),
    "schema": (
        "Does this change add or alter a database migration or table definition, so that the "
        "schema documentation needs updating?"
    ),
    "guides": (
        "Does this change alter scripts, the Makefile, cargo configuration or developer-workflow "
        "files, so that the developer guides need updating?"
    ),
    "ui_help": (
        "Does this change add or remove a frontend route or page component, so that the UI "
        "help pages need updating?"
    ),
}
_YES_AT = 0.5
_DIFF_CHARS = 6000


def _noul_questions(categories: list[str]) -> dict:
    return {
        name: {
            "type": "noul",
            "instructions": _CATEGORY_QUESTIONS[name],
            "criteria": {
                "true": "Yes, the documentation category needs updating.",
                "false": "No, the documentation category is unaffected.",
            },
        }
        for name in categories
    }


def _summary(files: list[str]) -> str:
    top = sorted({f.split("/")[0] for f in files})
    return f"{len(files)} file(s) changed under {', '.join(top[:4]) or 'no folder'}"


def classify(
    files: list[str],
    stat: str,
    diff_head: str,
    settled: dict[str, bool],
    numbers: dict[str, dict[str, float]] | None = None,
    cut: list[str] | None = None,
) -> dict | None:
    """What the changed files settle, and mike's answer for each category they leave open, in the
    dict the chat path returns. None when an open category got no usable answer."""
    open_ones = [name for name in _CATEGORY_QUESTIONS if name not in settled]
    if not open_ones:
        return {"summary": _summary(files), **settled}
    state = {"changed_files": files, "diff_summary": stat, "diff_head": diff_head}
    state["_learning"] = {name: (numbers or {}).get(name, {}) for name in open_ones}
    answers = client.decide(state, _noul_questions(open_ones), settled, git_util.head_commit(), cut)
    if answers is None:
        return None
    affected = dict(settled)
    for name in open_ones:
        answer = answers.get(name)
        value = answer.get("noul") if isinstance(answer, dict) else None
        if isinstance(value, bool) or not isinstance(value, (int, float)) or not 0 <= value <= 1:
            print(f"  analyze: mike gave no usable answer for {name!r} — using the chat classifier")
            return None
        affected[name] = value >= _YES_AT
    client.went_on_with([name for name, needed in affected.items() if needed])
    return {"summary": _summary(files), **affected}


def run() -> dict:
    files = git_util.changed_files()
    stat = git_util.diff_stat()
    diff = git_util.diff_full()
    diff_head = git_util.shared_out(diff, _DIFF_CHARS)
    cut = [f"the diff to {_DIFF_CHARS} characters, shared over its files"] if len(diff) > _DIFF_CHARS else []
    changes = git_util.changes()
    settled = obligations.settled(changes)
    numbers = obligations.numbers(changes, git_util.changed_lines())
    for name, needed in settled.items():
        print(f"  analyze: {name} is settled by the changed files: {'yes' if needed else 'no'}")

    decided = classify(files, stat, diff_head, settled, numbers, cut)
    if decided is not None:
        return decided

    user = f"""Changed files:
{chr(10).join(files)}

Diff summary:
{stat}

Diff (6 KB, shared out over the files):
{diff_head}

Return JSON with exactly this structure:
{{
  "summary": "one sentence — what changed, present tense",
  "architecture": true/false,
  "schema": true/false,
  "guides": true/false,
  "ui_help": true/false
}}

Criteria:
- architecture: true when crates/ changed in a way that alters system design, port layout,
  data flows, component responsibilities, or MCP tool count/shape.
- schema: true when migrations/ has new .sql files or existing ones changed.
- guides: true when scripts/, Makefile, .cargo/, or developer-workflow files changed.
- ui_help: true when frontend/src/routes/ gained or lost route files or page components."""

    raw = client.complete(_SYSTEM, user)
    parsed = _parse_classification(raw)
    if parsed is not None:
        return {**parsed, **settled}

    # A decorated first reply is a formatting slip, not evidence there's
    # nothing to document — retry once with the exact bad output called out
    # before conceding the run to the "nothing to update" fallback, so a
    # commit that genuinely needs docs updated doesn't silently get skipped.
    print(f"  analyze: first response unparseable ({raw[:200]!r}) — retrying with a corrective prompt")
    retry_user = (
        f"{user}\n\n"
        f"Your previous reply could not be parsed as JSON:\n{raw[:500]}\n\n"
        f"Reply with ONLY the JSON object — no markdown fence, no explanation, "
        f"nothing before or after the braces."
    )
    raw = client.complete(_SYSTEM, retry_user)
    parsed = _parse_classification(raw)
    if parsed is not None:
        return {**parsed, **settled}

    print(
        f"  analyze: retry also unparseable ({raw[:200]!r}) — falling back to "
        f"'nothing to update'; this run's classification failed, doc drift may "
        f"go undetected for this commit"
    )
    return {**_FALLBACK_ANALYSIS, **settled}


def _parse_classification(raw: str) -> dict | None:
    parsed = git_util.parse_json_lenient(raw)
    if isinstance(parsed, dict) and _REQUIRED_KEYS.issubset(parsed):
        return parsed
    return None
