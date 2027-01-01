"""Asks a running server of readers: shared pages, limits, bad requests, several callers. reader_check.py <address> <port>"""
import http.client, json, random, socket, struct, sys, threading, time
host, port = sys.argv[1], int(sys.argv[2]); random.seed(3)
class Line:
    def __init__(s): s.c = http.client.HTTPConnection(host, port, timeout=10); s.c.connect(); s.c.sock.setsockopt(6, 1, 1)
    def post(s, body, name, **more): s.c.request("POST", "/read", body, {"x-reader": name, **more}); r = s.c.getresponse(); return r.status, r.read(), dict(r.getheaders())
    def pages(s, pages, name=None, **more):
        w = [len(pages)]
        for shared, parts in pages:
            w += [len(shared), len(parts), *shared]
            for ids, marks, asks in parts: w += [len(ids), len(marks), len(asks), *ids, *marks, *asks]
        st, b, h = s.post(struct.pack(f"<{len(w)}I", *w), name or meta["name"], **more); assert st == 200, (st, b); s.spent = float(h["x-read-ms"]); out = []; at = 0
        while at < len(b): n = struct.unpack_from("<I", b, at)[0]; out.append(struct.unpack_from(f"<{n}f", b, at + 4)); at += 4 + 4 * n
        return out
c = http.client.HTTPConnection(host, port); c.request("GET", "/reader"); r = c.getresponse(); newest = r.getheader("x-newest"); meta = json.loads(r.read()); L = Line()
fixed = [i for i, q in enumerate(meta["questions"]) if q not in meta["dynamic"]]; moving = [i for i, q in enumerate(meta["questions"]) if q in meta["dynamic"]]
text = lambda n: [50281] + [random.randrange(200, 40000) for _ in range(n - 2)] + [50282]
part = lambda n: (text(n), sorted(random.sample(range(1, n - 1), 3)), random.sample(fixed, 2) + random.sample(moving, 1))
far = lambda a, b: max(abs(x - y) for p, q in zip(a, b) for x, y in zip(p, q)); worst = []
for _ in range(12):
    shared, parts = text(random.randint(20, 200)), [part(random.randint(12, 130)) for _ in range(random.randint(2, 6))]; alone = [L.pages([(shared, [p])]) for p in parts]; order = random.sample(range(len(parts)), len(parts)); got = L.pages([(shared, [parts[i] for i in order])])
    for k, i in enumerate(order): worst.append(far(alone[i], got[3 * k:3 * k + 3]))
    two = L.pages([(shared, parts[:1]), (shared, parts[1:])]); worst.append(far(two[:3], alone[0]))
print(f"a part alone, among others, in another place: {len(worst)} parts, largest difference in a share {max(worst):.4f}"); assert max(worst) < 0.01
p = part(60); a, b = L.pages([(text(100), [p])]), L.pages([(text(100), [p])]); print(f"another shared text does change the answer: {far(a, b):.3f}")
for n in (2, 63, 64, 65, 512, 513, 1023, 1024): ids = text(n); s = L.pages([([], [(ids, [0, n - 1], [fixed[0], moving[0]])])]); assert abs(sum(s[0]) - 1) < 1e-3 and abs(sum(s[1]) - 1) < 1e-3 and len(s[1]) == 2, (n, s)
print("lengths 2 to 1,024: right")
u = lambda *w: struct.pack(f"<{len(w)}I", *w); bad = {"empty": b"", "cut off": u(1, 0, 1, 5, 0, 1, 1, 2), "token too large": u(1, 0, 1, 1, 0, 1, 99999, 0), "question too large": u(1, 0, 1, 1, 0, 1, 5, 9999), "mark outside": u(1, 0, 1, 1, 1, 1, 5, 7, 0), "seven parts": u(1, 0, 7), "huge count": u(4294967295), "huge tokens": u(1, 0, 1, 4294967295, 4294967295, 4294967295), "too long": u(1, 600, 1, *[5] * 600, 500, 0, 1, *[5] * 500, 0)}
got = {k: L.post(v, meta["name"])[0] for k, v in bad.items()}; assert set(got.values()) == {400}, got; assert L.post(u(0), "nobody")[0] == 409 and L.pages([]) == []; print(f"{len(got)} bad requests refused")
s = socket.create_connection((host, port)); w = u(1, 0, 1, 4, 0, 1, 50281, 300, 301, 50282, fixed[0]); q = f"POST /read HTTP/1.1\r\nHost: x\r\nX-Reader: {meta['name']}\r\nContent-Length: {len(w)}\r\n\r\n".encode() + w
for i in range(0, len(q), 37): s.sendall(q[i:i + 37]); time.sleep(0.002)
one = s.recv(4096); s.sendall(q + q); time.sleep(0.1); both = s.recv(8192); assert one.startswith(b"HTTP/1.1 200") and both.count(b"HTTP/1.1 200") == 2; print("in small pieces and two at once: right"); s.close()
want = [part(random.randint(20, 400)) for _ in range(8)]; right = [L.pages([([], [p])]) for p in want]; wrong = []; ms = []
def caller(k):
    l = Line()
    for j in range(60): i = (j + k) % 8; t = time.perf_counter(); g = l.pages([([], [want[i]])]); ms.append((time.perf_counter() - t) * 1e3); wrong.append(far(g, right[i]) > 2e-3); time.sleep(0.02)
T = [threading.Thread(target=caller, args=(k,)) for k in range(6)]; [t.start() for t in T]; [t.join() for t in T]; ms.sort(); assert not sum(wrong); print(f"6 callers at once: {len(ms)} calls, all right, median {ms[len(ms)//2]:.1f} ms, 95% {ms[int(len(ms)*.95)]:.1f}, worst {ms[-1]:.1f}")
long = [([], [part(400)]) for _ in range(20)]; busy = [threading.Thread(target=lambda: Line().pages(long)) for _ in range(6)]; one, spent = [([], [part(400)])], {"waited": [], "background": []}; [t.start() for t in busy]; time.sleep(0.05)
while all(t.is_alive() for t in busy):
    for lane in spent: L.pages(one, **{"x-lane": lane}); spent[lane].append(L.spent)
[t.join() for t in busy]; middle = lambda x: sorted(x)[len(x) // 2] if x else float("inf"); first, behind = (middle(x[:-1]) for x in spent.values()); print(f"beside 6 long requests: {first:.1f} ms for a call somebody waits for, {behind:.1f} for the others"); assert first < behind / 2
