"""Why a decision was drawn, packed so that the reviewer does not read it by accident before answering.

It is sealed, not secret: anyone can open it with this module. Each seal belongs to one decision, all have the
same length, and the same reason looks different on every decision.
"""
import base64
import hashlib
import math
import struct

FACT = "sample_draw"
# A seal keeps places in this list, so a new reason goes at the end.
REASONS = ("answers_differ", "close_call", "call_failed", "answer_mix", "few_examples", "candidate_differs")
# Nothing is drawn for candidate_differs any more. Its place stays, so that older draws still open.
DRAWN_FOR = tuple(name for name in REASONS if name != "candidate_differs")
PARTS = ("random", "focus")
NAMES = ("sample", "part", "reason", "chance", *REASONS)
SHAPE = struct.Struct(">B5sBBHd")
VERSION = 2
LEGACY_REASONS = 5
NOTHING = 255
CHECK = 4


def stream(item, length):
    return hashlib.sha256(f"mike observe draw {item}".encode()).digest()[:length]


def check(body, item):
    return hashlib.sha256(body + f"/{item}".encode()).digest()[:CHECK]


def close(item, sample, part, reason=None, chance=None, holds=()):
    code = NOTHING if reason is None else REASONS.index(reason)
    # An older reader skips unknown versions, but would index past its list of reasons.
    version = 1 if code == NOTHING or code < LEGACY_REASONS else VERSION
    body = SHAPE.pack(version, bytes.fromhex(sample), PARTS.index(part), code,
                      sum(1 << REASONS.index(name) for name in holds), math.nan if chance is None else chance)
    whole = body + check(body, item)
    hidden = bytes(one ^ other for one, other in zip(whole, stream(item, len(whole))))
    return "d" + base64.b32encode(hidden).decode().rstrip("=").lower()


def opened(text, item):
    """What the seal says, or None when it is no seal of this decision."""
    if not isinstance(text, str) or not text.startswith("d") or item is None:
        return None
    try:
        hidden = base64.b32decode(text[1:].upper() + "=" * (-len(text[1:]) % 8))
    except ValueError:
        return None
    if len(hidden) != SHAPE.size + CHECK:
        return None
    whole = bytes(one ^ other for one, other in zip(hidden, stream(item, len(hidden))))
    body = whole[:SHAPE.size]
    if whole[SHAPE.size:] != check(body, item) or body[0] not in (1, VERSION):
        return None
    _, sample, part, reason, holds, chance = SHAPE.unpack(body)
    if part >= len(PARTS) or (reason != NOTHING and reason >= len(REASONS)):
        return None
    return {"sample": sample.hex(), "part": PARTS[part], "reason": None if reason == NOTHING else REASONS[reason],
            "chance": None if math.isnan(chance) else chance,
            **{name: bool(holds >> at & 1) for at, name in enumerate(REASONS)}}
