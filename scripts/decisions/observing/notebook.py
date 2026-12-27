"""A session's own notebook, through mike's inspect API."""
import contextlib
import fcntl
import json
import os
import pathlib
import tempfile
import urllib.error
import urllib.parse
import urllib.request
import uuid

from . import contract

PAGE = 500


class Failed(Exception):
    pass


class Unresolved(Failed):
    """mike answers, and knows no session for this Codex thread."""


def base_url():
    return os.environ.get("MIKE_INSPECT_URL", "http://127.0.0.1:9989").rstrip("/")


def call(method, path, body=None, **query):
    address = base_url() + path + ("?" + urllib.parse.urlencode(query) if query else "")
    request = urllib.request.Request(address, method=method, headers={"content-type": "application/json"},
                                     data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(request, timeout=20) as reply:
            return json.load(reply)
    except urllib.error.HTTPError as refused:
        with refused:
            raise (Unresolved if refused.code == 404 else Failed)(
                f"mike refused {method} {path} (HTTP {refused.code}): {said(refused)}") from None
    except (OSError, ValueError) as error:
        raise Failed(f"mike does not answer at {base_url()}: {getattr(error, 'reason', error)}") from None


def said(refused):
    text = refused.read(2000).decode(errors="replace")
    try:
        answer = json.loads(text)
        text = answer.get("message") or answer.get("error") or ""
    except (ValueError, AttributeError):
        pass
    return str(text)[:200]


def as_uuid(text):
    try:
        found = str(uuid.UUID(text))
    except (ValueError, TypeError, AttributeError):
        return None
    return found if found == str(text).lower() else None


def named(given, option="--session"):
    found = as_uuid(given)
    if not found:
        raise Failed(f"{option} must be a session's full UUID")
    return found


def caller():
    """The session that runs this command, or None when nothing says which it is.

    A Codex session started from Claude inherits Claude's variable, so the Codex thread counts first.
    """
    thread = os.environ.get("CODEX_THREAD_ID", "").strip()
    if not thread:
        return as_uuid(os.environ.get("CLAUDE_CODE_SESSION_ID"))
    found = as_uuid(call("GET", "/api/codex/session", thread_id=thread).get("session_id"))
    if not found:
        raise Unresolved("mike returned no session for this Codex thread")
    return found


def reader(given, option="--session"):
    """The session to look through: any that is named, else the caller."""
    return caller() if given is None else named(given, option)


def writer(given):
    """The session whose notebook may be written: only the caller's own. A name counts only when nobody knows the caller."""
    wanted = None if given is None else named(given)
    try:
        own = caller()
    except Unresolved:
        if wanted is None:
            raise
        own = None
    if own and wanted and own != wanted:
        raise Failed(f"this is session {own}, and a session writes only in its own notebook. "
                     f"Run this from session {wanted}, or leave --session out to use this one's")
    found = own or wanted
    if found is None:
        raise Failed("no session is known here: pass --session, the UUID of this session")
    return found


def notes(session, kind=contract.KIND, **filters):
    found = []
    while True:
        page = call("GET", f"/api/sessions/{session}/notes", kind=kind, order="asc",
                    limit=PAGE, offset=len(found), **filters)
        found += page
        if len(page) < PAGE:
            return found


@contextlib.contextmanager
def one_writer(session):
    folder = pathlib.Path(os.environ.get("XDG_RUNTIME_DIR") or tempfile.gettempdir())
    path = folder / f"mike-observe-{session}.lock"
    with os.fdopen(os.open(path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600), "r+") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def what_stands(session):
    """Each observation the notebook already holds, and the target it gives each item."""
    same, targets = {}, {}
    for note in notes(session, status="done", tag=contract.TAG):
        if contract.note_faults(note["data"]):
            continue
        for one in note["data"]["observations"]:
            same.setdefault(contract.canonical([note["data"]["question"], one]), note["note_uuid"])
            if one.get("item_id") and one["target"] is not None:
                targets.setdefault(one["item_id"], (one["target"], note["note_uuid"]))
    return same, targets


def record(session, data):
    """Writes what the notebook does not hold yet, in notes of at most a hundred observations."""
    with one_writer(session):
        same, targets = what_stands(session)
        keys = [contract.canonical([data["question"], one]) for one in data["observations"]]
        new = [one for one, key in zip(data["observations"], keys) if key not in same]
        clashes = [f"item {one['item_id']}: note {targets[one['item_id']][1]} says {targets[one['item_id']][0]!r}; "
                   "withdraw that note first" for one in new
                   if one.get("item_id") in targets and one["target"] not in (None, targets[one["item_id"]][0])]
        if clashes:
            raise contract.Refused(clashes)
        written = []
        for start in range(0, len(new), contract.MOST):
            part = contract.checked({**data, "observations": new[start:start + contract.MOST]})
            stored = call("POST", f"/api/sessions/{session}/notes", contract.note(part))
            if contract.canonical(stored.get("data")) != contract.canonical(part) or stored.get("status") != "done":
                raise Failed(f"mike stored note {stored.get('note_uuid')} differently from what was sent")
            written.append(stored["note_uuid"])
    return {"session": session, "recorded": len(new), "already_recorded": len(keys) - len(new), "notes": written,
            "standing_notes": sorted({same[key] for key in keys if key in same})}


def log_sample(session, note):
    """Keeps which decisions were drawn, once for each sample, so that the ones nobody reviewed can be counted."""
    with one_writer(session):
        for held in notes(session, kind=note["kind"], status="done", tag=note["tags"][0]):
            if held["data"].get("sample") == note["data"]["sample"]:
                return held["note_uuid"]
        return call("POST", f"/api/sessions/{session}/notes", note)["note_uuid"]


def withdraw(session, note):
    wanted = as_uuid(note)
    if not wanted:
        raise Failed("a note is named by its full UUID")
    held = next((one for one in notes(session) if one["note_uuid"] == wanted), None)
    if held is None:
        raise Failed("this session's notebook has no observations note with that id")
    if held["status"] != "cancelled":
        held = call("PATCH", f"/api/sessions/{session}/notes/{wanted}", {"status": "cancelled"})
    return {"session": session, "note": wanted, "status": held["status"]}
