"""Temporary, worker-only CPU state. A checkpoint can never answer a request."""
import hashlib
import os
import re
import shutil
import stat
import subprocess
import tempfile
import time
from pathlib import Path

import artifacts
import cohort
from cohort import ROOT, Unavailable

MAX_AGE = 24 * 60 * 60
MAX_JOBS = 4
MAX_ROWS = 8192
MAX_VECTOR = 4096
MAX_BYTES = 96 << 20
BLOCK = 16
NAME = re.compile(r"[0-9a-f]{64}[.][0-9a-f]{64}[.][0-9a-f]{64}")


def checked(path):
    info = path.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_mode & 0o077 or info.st_uid != os.getuid():
        raise Unavailable("The checkpoint directory must be private")
    return info


def folder(create=False):
    path = artifacts.private_root(create=create) / "resume"
    if create:
        path.mkdir(mode=0o700, exist_ok=True)
    if path.exists() or path.is_symlink():
        checked(path)
    return path


def slot(meta, code):
    return cohort.digest([code, meta["id"], meta["manifest_digest"]])


def directories(root):
    for path in root.iterdir():
        if NAME.fullmatch(path.name):
            age = time.time() - checked(path).st_mtime
            if 0 <= age < MAX_AGE:
                for orphan in path.glob("*.partial"):
                    orphan.unlink()
                yield path
            else:
                shutil.rmtree(path)


def prune():
    """With the worker lock held, drop superseded or revoked comparisons."""
    root = folder()
    if not root.exists() or not (paths := list(directories(root))):
        return
    code = artifacts.code_digest()
    try:
        jobs = cohort.query((ROOT / "pending.sql").read_text(), completed="{}")
    except (Unavailable, subprocess.SubprocessError, OSError):
        # The hard expiry still applies. Never resume without a fresh proof.
        return
    latest = {slot(job, code): job["id"] for job in jobs}
    for path in paths:
        key, evidence, _ = path.name.split(".")
        if key in latest:
            try:
                if cohort.digest(list(cohort.read_run(latest[key]))) == evidence:
                    continue
            except (Unavailable, subprocess.SubprocessError, OSError):
                continue
        shutil.rmtree(path)


class Pending:
    """One mutable slot per current run, bound to the complete training recipe."""

    def __init__(self, report, budget):
        root = folder(create=True)
        key = slot(report, report["code_digest"])
        self.recipe = cohort.digest(report)
        self.path = root / ".".join((key, report["evidence_digest"], self.recipe))
        if not NAME.fullmatch(self.path.name) or self.path.parent != root:
            raise Unavailable("Invalid checkpoint key")
        for path in list(directories(root)):
            if path.name.startswith(key + ".") and path != self.path:
                shutil.rmtree(path)
        self.path.mkdir(mode=0o700, exist_ok=True)
        checked(self.path)
        others = [path for path in directories(root) if path != self.path]
        for path in sorted(others, key=lambda d: d.stat().st_mtime, reverse=True)[MAX_JOBS - 1:]:
            shutil.rmtree(path)
        self.budget = budget
        self.counts = report["checkpoint"] = {}

    def clear(self):
        if self.path.exists():
            checked(self.path)
            shutil.rmtree(self.path)

    def checksum(self, name, payload):
        checksum = hashlib.sha256((self.recipe + name).encode())
        checksum.update(payload)
        return checksum.digest()

    def write(self, name, tensors):
        from safetensors.torch import save

        size = sum(t.numel() * t.element_size() for t in tensors.values())
        if size > MAX_BYTES:
            raise Unavailable("Checkpoint exceeds the local size limit")
        self.budget(3 * size)
        payload = save(tensors)
        if len(payload) > MAX_BYTES:
            raise Unavailable("Checkpoint exceeds the local size limit")
        with tempfile.NamedTemporaryFile(dir=self.path, suffix=".partial", delete=False) as tmp:
            try:
                tmp.write(self.checksum(name, payload))
                tmp.write(payload)
                tmp.flush()
                os.fsync(tmp.fileno())
                os.replace(tmp.name, self.path / name)
            finally:
                Path(tmp.name).unlink(missing_ok=True)

    def read(self, name):
        from safetensors import SafetensorError
        from safetensors.torch import load

        path = self.path / name
        if not path.exists() and not path.is_symlink():
            return None
        info = path.lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_mode & 0o077 or info.st_uid != os.getuid()
                or info.st_nlink != 1 or not 32 < info.st_size <= MAX_BYTES + 32):
            self.invalid()
        self.budget(3 * info.st_size)
        with path.open("rb") as stream:
            expected = stream.read(32)
            payload = stream.read(info.st_size - 31)
        if len(payload) != info.st_size - 32 or expected != self.checksum(name, payload):
            self.invalid()
        try:
            return load(payload)
        except (SafetensorError, RuntimeError, ValueError):
            self.invalid()

    def invalid(self):
        self.clear()
        raise Unavailable("Invalid checkpoint. The next attempt will start clean")

    def vectors(self, stage, items, width, encode):
        import torch

        if len(items) > MAX_ROWS or not 0 < width <= MAX_VECTOR:
            raise Unavailable("The comparison exceeds the checkpoint capacity")
        blocks = []
        self.counts[stage] = progress = {"reused": 0, "done": 0, "rows": len(items)}
        for start in range(0, len(items), BLOCK):
            self.budget()
            batch = items[start:start + BLOCK]
            name = f"{stage}-{start}"
            saved = self.read(name)
            x = torch.empty((0, width)) if saved is None else saved.get("features")
            if (x is None or x.ndim != 2 or x.dtype != torch.float32 or x.shape[1] != width
                    or len(x) > len(batch) or not torch.isfinite(x).all()):
                self.invalid()
            progress["reused"] += len(x)
            progress["done"] += len(x)
            for item in batch[len(x):]:
                self.budget()
                row = encode(item)
                if row.shape != (1, width) or not torch.isfinite(row).all():
                    raise Unavailable("A feature row is invalid")
                x = torch.cat((x, row))
                self.write(name, {"features": x})
                progress["done"] += 1
            blocks.append(x)
        return torch.cat(blocks)

    def save_step(self, optimizer, params, done):
        import torch

        state = {"done": torch.tensor(done), "rng": torch.get_rng_state()}
        for i, param in enumerate(params):
            state[f"p{i}"] = param.detach()
            for key in ("step", "exp_avg", "exp_avg_sq"):
                state[f"{i}.{key}"] = optimizer.state[param][key]
        self.write("training", state)
        self.counts["train"]["done"] = done

    def restore_step(self, optimizer, params, rows, batch):
        import torch

        self.counts["train"] = progress = {"done": 0, "reused": 0, "rows": rows}
        saved = self.read("training")
        if saved is None:
            return 0

        def take(key, template):
            value = saved.pop(key, None)
            if (value is None or value.shape != template.shape or value.dtype != template.dtype
                    or not torch.isfinite(value).all()):
                self.invalid()
            return value

        done = take("done", torch.tensor(0)).item()
        if not 0 < done <= rows or (done != rows and done % batch):
            self.invalid()
        with torch.no_grad():
            for i, param in enumerate(params):
                param.copy_(take(f"p{i}", param))
                step = take(f"{i}.step", torch.tensor(0.0))
                if step.item() != (done + batch - 1) // batch:
                    self.invalid()
                optimizer.state[param] = {"step": step, "exp_avg": take(f"{i}.exp_avg", param),
                                          "exp_avg_sq": take(f"{i}.exp_avg_sq", param)}
        try:
            torch.set_rng_state(take("rng", torch.get_rng_state()))
        except RuntimeError:
            self.invalid()
        if saved:
            self.invalid()
        progress.update(done=done, reused=done)
        return done
