"""OpenRouter API client — thin wrapper around the chat completions endpoint."""

import os
import uuid

import httpx

DEFAULT_MODEL = "anthropic/claude-haiku-4-5"
DECISIONS_POINT = "docs_agent"
DECISIONS_QUESTION_SET = "docs_agent_v1"
INSPECT_URL = os.environ.get("MIKE_INSPECT_URL", "http://127.0.0.1:9989")
_TIMEOUT = 120
_DECISIONS_TIMEOUT = 10
# One run of the script is one process. mike knows its answers by this id until the script says it used them.
RUN = str(uuid.uuid4())


def decide(
    state: dict,
    questions: dict,
    settled: dict[str, bool] | None = None,
    commit: str | None = None,
    cut: list[str] | None = None,
    point: str = DECISIONS_POINT,
) -> dict | None:
    """Ask mike's decision model typed questions about `state` through mike's decisions route, so
    the call is recorded in decisions.records like every other decision point. `settled` holds what
    the changed files already settled; it is recorded and not asked. `commit` names the change.
    `cut` says which parts of `state` are shorter than the original.

    Returns the `answers` object when it decided, or None when the decisions
    layer is off for this point, mike cannot be reached, or the call failed, so
    the caller falls back to the chat-completions path. Never raises."""
    try:
        resp = httpx.post(
            f"{INSPECT_URL.rstrip('/')}/api/decisions/ask",
            json={
                "point": point,
                "question_set": DECISIONS_QUESTION_SET,
                "state": state,
                "questions": questions,
                "settled": settled or {},
                "commit": commit,
                "run": RUN,
                "cut": cut or [],
            },
            timeout=_DECISIONS_TIMEOUT,
        )
        if not resp.is_success:
            print(f"  mike decisions error {resp.status_code}: {resp.text[:300]}")
            return None
        body = resp.json()
    except (httpx.HTTPError, ValueError) as err:
        print(f"  mike decisions call failed: {err}")
        return None
    if not isinstance(body, dict) or body.get("decided_by", "off") == "off":
        return None
    print(f"  mike: answered by {body.get('answered_by') or body['decided_by']}")
    answers = body.get("answers")
    return answers if isinstance(answers, dict) else None


def went_on_with(categories: list[str]) -> None:
    """Tell mike which categories this run goes on to update, so that its answers count as used.
    Never raises: the documentation is updated whether or not mike hears of it."""
    if not categories:
        return
    try:
        resp = httpx.post(
            f"{INSPECT_URL.rstrip('/')}/api/decisions/ask/used",
            json={"run": RUN, "categories": categories},
            timeout=_DECISIONS_TIMEOUT,
        )
        if not resp.is_success:
            print(f"  mike did not take the report {resp.status_code}: {resp.text[:300]}")
    except httpx.HTTPError as err:
        print(f"  mike could not be told what was used: {err}")


def complete(system: str, user: str, model: str = DEFAULT_MODEL) -> str:
    api_key = os.environ["OPENROUTER_API_KEY"]
    resp = httpx.post(
        "https://openrouter.ai/api/v1/chat/completions",
        headers={
            "Authorization": f"Bearer {api_key}",
            "HTTP-Referer": "https://github.com/temet-ai/mike",
            "X-Title": "temet-proxy docs-agent",
        },
        json={
            "model": model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user},
            ],
            "temperature": 0.1,
        },
        timeout=_TIMEOUT,
    )
    if not resp.is_success:
        print(f"  OpenRouter error {resp.status_code}: {resp.text[:500]}")
    resp.raise_for_status()
    return resp.json()["choices"][0]["message"]["content"].strip()
