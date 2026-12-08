"""The one identity file of this machine, shared with the proxy.

The proxy (crates/mike-base/src/machine_identity.rs) reads and creates the same file, so every
Python tool and the proxy register checkouts under one machine_uuid. The file keeps only the
uuid; the machine's name lives in mike's machine state (`mike machine show --self --json`).
An older file may still carry a machine_name, which is used when mike cannot answer.
"""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import uuid

from .collector import atomic_write

FILE_NAME = 'machine.json'


def default_state_dir(env=None, home=None):
    """XDG_STATE_HOME/mike, or ~/.local/state/mike when XDG_STATE_HOME is unset or empty."""
    env = os.environ if env is None else env
    base = env.get('XDG_STATE_HOME')
    if base:
        return Path(base) / 'mike'
    return (Path(home) if home else Path.home()) / '.local' / 'state' / 'mike'


def name_from_mike(mike='mike', timeout=10):
    """This machine's name as mike's machine state has it, or None when mike cannot say."""
    if shutil.which(mike) is None:
        return None
    try:
        out = subprocess.run([mike, 'machine', 'show', '--self', '--json'], capture_output=True,
                             text=True, timeout=timeout, check=False)
    except (OSError, subprocess.SubprocessError):
        return None
    if out.returncode != 0:
        return None
    try:
        name = json.loads(out.stdout).get('name')
    except (ValueError, AttributeError):
        return None
    return name if isinstance(name, str) and name else None


def machine_identity(state_dir=None, name_lookup=None):
    """The machine's uuid from machine.json (created on first use) and its name.

    The name comes from mike's machine state, then the file's old machine_name, then the
    hostname.
    """
    path = Path(state_dir if state_dir is not None else default_state_dir()) / FILE_NAME
    if not path.exists():
        atomic_write(path, json.dumps({'machine_uuid': str(uuid.uuid4())}, indent=2) + '\n')
    stored = json.loads(path.read_text())
    name = (name_lookup or name_from_mike)() or stored.get('machine_name') or socket.gethostname()
    return {'machine_uuid': stored['machine_uuid'], 'machine_name': name}
