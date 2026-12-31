"""Let the live model use the GPU between examples. No thread or service outlives the job."""
import ipaddress
from pathlib import Path
import plistlib
import socket
import struct
import time

PACKET = struct.Struct("!8sQ")
ACTIVITY = b"mike-v1A"
WAITED = b"mike-v1W"
CREDIT = 10.0
RESERVE = 4.0
QUIET = 60.0


def listener(plist):
    with plist.open("rb") as source:
        args = plistlib.load(source)["ProgramArguments"]
    host = ipaddress.ip_address(args[args.index("--host") + 1])
    port = int(args[args.index("--port") + 1])
    if host.is_unspecified or host.is_multicast or not host.is_private:
        raise ValueError("expected a local address")
    channel = socket.socket(socket.AF_INET if host.version == 4 else socket.AF_INET6,
                            socket.SOCK_DGRAM)
    try:
        channel.bind((str(host), port))
        channel.setblocking(False)
        return channel
    except OSError:
        channel.close()
        raise


class LiveFirst:
    def __init__(self, channel, pause, report, clock=time):
        self.channel, self.pause, self.report, self.clock = channel, pause, report, clock
        self.last = clock.monotonic()
        self.started = self.last
        self.credit = CREDIT
        self.active = self.waited = 0.0
        self.total = 0.0

    def receive(self, now):
        wall_ms = self.clock.time_ns() // 1_000_000
        for _ in range(64):
            try:
                data = self.channel.recv(PACKET.size + 1)
            except BlockingIOError:
                break
            if len(data) != PACKET.size:
                continue
            kind, sent = PACKET.unpack(data)
            age = wall_ms - sent
            if age < -250:
                continue
            start = now - max(0, age) / 1000
            if kind == WAITED:
                self.waited = max(self.waited, start + 0.75)
            elif kind == ACTIVITY:
                self.active = max(self.active, start + 5)

    def delay(self, now):
        if self.waited > now:
            return min(self.waited - now, self.credit)
        return min(self.active - now, self.credit - RESERVE)

    def evaluate(self, evaluate, loss, gradients):
        """Evaluate the forward pass and then work back from the output layer."""
        layers = gradients.get("model", {}).get("layers") if isinstance(gradients, dict) else None
        quiet = self.clock.monotonic() - max(self.started, self.active, self.waited) >= QUIET
        if self.channel is None or quiet or not isinstance(layers, list) or len(layers) <= 4:
            evaluate(loss, gradients)
            return
        evaluate(loss)
        for end in range(len(layers), 4, -4):
            self.make_room()
            evaluate(layers[end - 4:end])
        self.make_room()
        evaluate(gradients)

    def make_room(self):
        if self.channel is None:
            return
        now = self.clock.monotonic()
        self.credit = min(CREDIT, self.credit + (now - self.last) / 5)
        spent = 0.0
        while True:
            try:
                self.receive(now)
            except OSError:
                self.channel.close()
                self.channel = None
                self.report("signal unavailable")
                break
            delay = self.delay(now)
            if delay < 0.001 or self.pause.exists():
                break
            self.clock.sleep(min(0.05, delay))
            end = self.clock.monotonic()
            self.credit = max(0.0, self.credit - (end - now))
            spent += end - now
            now = end
        if spent:
            self.total += spent
            self.report(f"yielded {spent:.3f} s, total {self.total:.3f} s")
        self.last = now


def for_run(root, phase):
    def report(message):
        try:
            with (root / "run.log").open("a") as log:
                print(time.strftime("%H:%M:%S"), phase, message, file=log)
        except OSError:
            pass

    try:
        channel = listener(Path.home() / "Library/LaunchAgents/ai.temet.mike.local-judge.plist")
    except (OSError, ValueError, IndexError, KeyError, TypeError, plistlib.InvalidFileException):
        report("signal unavailable")
        channel = None
    else:
        report("listening for live calls")
    return LiveFirst(channel, root / "pause", report)
