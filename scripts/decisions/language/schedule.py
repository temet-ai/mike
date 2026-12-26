#!/usr/bin/env python3
"""Check the selected Linux training host. Install its user timer only on explicit request."""
import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

import reader
from cohort import ROOT, Unavailable

SERVICE = "mike-language-replay.service"
TIMER = "mike-language-replay.timer"
PACKAGES = {"torch": "2.14.1", "transformers": "5.27.0", "safetensors": "0.8.0"}


def runtime():
    if sys.version_info[:2] != (3, 12):
        raise Unavailable("Use the tested Python 3.12 environment")
    try:
        versions = {key: version(key) for key in PACKAGES}
    except PackageNotFoundError as exc:
        raise Unavailable("Install the local reader dependencies before scheduling") from exc
    if any(versions[name].split("+")[0] != expected for name, expected in PACKAGES.items()):
        raise Unavailable("The Python packages differ from the tested reader versions")
    return versions


def units(host, base):
    if host != socket.gethostname() or not re.fullmatch(r"[a-zA-Z0-9_.-]+", host):
        raise Unavailable("Run on the selected training host using its exact hostname")
    state = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state")
    # Resolve the script and data directories. Keep the interpreter's venv symlink.
    paths = dict(ROOT=ROOT, BASE=base.resolve(strict=True), STATE=state, PYTHON=Path(sys.executable))
    for path in paths.values():
        if not path.is_absolute() or not re.fullmatch(r"[a-zA-Z0-9_/+. -]+", str(path)):
            raise Unavailable("Use absolute paths without unit substitutions or escapes")
    data = (ROOT / (SERVICE + ".in")).read_text().replace("@HOST@", host)
    for key, value in paths.items():
        data = data.replace(f"@{key}@", str(value))
    return {SERVICE: data, TIMER: (ROOT / TIMER).read_text()}


def install(files, directory):
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    for name, data in files.items():
        target = directory / name
        if target.is_symlink() or (target.exists() and not target.read_text().startswith(data.splitlines()[0] + "\n")):
            raise Unavailable(f"Refusing to overwrite an unrelated {name}")
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        paths = [Path(tmp) / name for name in files]
        for path in paths:
            path.write_text(files[path.name])
        subprocess.run(["systemd-analyze", "--user", "verify", *paths], check=True, timeout=30)
        for path in paths:
            path.replace(directory / path.name)
    subprocess.run(["systemctl", "--user", "daemon-reload"], check=True, timeout=30)
    subprocess.run(["systemctl", "--user", "enable", "--now", TIMER], check=True, timeout=30)
    subprocess.run(["systemctl", "--user", "is-active", "--quiet", TIMER], check=True, timeout=30)


def main(args):
    os.umask(0o077)
    files = units(args.host, args.base)
    for binary in ("docker", "systemd-analyze", "systemctl"):
        if not shutil.which(binary):
            raise Unavailable(f"Missing local prerequisite {binary}")
    versions = runtime()
    # A streaming integrity check does not load the base, import torch or run a comparison.
    digest = reader.verify_files(args.base, reader.Budget(600, None, reserve_gib=1))
    if args.install:
        config = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
        install(files, config / "systemd/user")
    print(json.dumps({"base_digest": digest, "packages": versions, "timer_enabled_by_command": args.install}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", required=True)
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--install", action="store_true", help="Install and enable the hourly user timer")
    try:
        main(parser.parse_args())
    except Unavailable as exc:
        sys.exit(str(exc))
    except (OSError, subprocess.SubprocessError) as exc:
        sys.exit(f"Cannot verify or install the worker ({type(exc).__name__})")
