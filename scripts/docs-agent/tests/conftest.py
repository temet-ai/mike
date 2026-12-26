"""Make the docs-agent modules importable — the package is run as a script
(`python scripts/docs-agent`), so there is no installed package to import from."""

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent.parent))

import client

# A test that undoes the stub below still cannot reach the mike that runs on this machine.
client.INSPECT_URL = "http://127.0.0.1:1"


@pytest.fixture(autouse=True)
def no_decisions_call(monkeypatch):
    """No test reaches mike's decisions route unless it stubs the call."""
    monkeypatch.setattr(client, "decide", lambda *args, **kwargs: None)
