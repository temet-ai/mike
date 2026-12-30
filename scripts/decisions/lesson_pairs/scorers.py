"""The two orderings: Mike's prompt match, and a cross encoder that reads request and lesson together.

Both run on this machine, read the same recorded words and start nothing and download nothing. A scorer is any
object with a `name` and `score(task, texts, before) -> [float]`, higher for a better fit, so another probe can
take the challenger's place in compare.run.
"""
import hashlib
import http.client
import ipaddress
import json
import math
import time
from pathlib import Path
from urllib.parse import urlsplit

from .evidence import Unavailable, query

RERANKER = "http://127.0.0.1:11435"
EMBEDDER = "http://127.0.0.1:11434"
# What Mike's own client sends to the reranker (crates/mike-base/src/analysis/rerank/mod.rs).
MIKE_QUERY_CHARS = 600
MIKE_DOCUMENT_CHARS = 600
# The recorder keeps 700 characters of a lesson. With them this stays inside the 2,048 tokens the server reads at once.
WHOLE_QUERY_CHARS = 3_000
WHOLE_DOCUMENT_CHARS = 700
MOST_LESSONS = 32


# The limits of the language worker, in the same two minutes. The proxy adds lessons itself, so no client ever reports
# on those prompts: only the server's own time can say that one was late.
LATE = """
SELECT json_build_object('late', count(*)) FROM decisions.lesson_prompt_timings
 WHERE observed_at BETWEEN now() - interval '2 minutes' AND now() - interval '2 seconds'
   AND (server_outcome IS DISTINCT FROM 'ok' OR server_us IS NULL OR server_us > 2400000
        OR (client <> 'proxy' AND (client_outcome IS DISTINCT FROM 'ok' OR prompt_ms IS NULL OR prompt_ms > 2500)));
"""
LOOK_EVERY = 10
LONGEST_REST = 1.0


class Busy(Unavailable):
    """Live prompts come first. Nothing is wrong: run it again later."""


def live_prompts_are_late():
    return query(LATE)[0]["late"] > 0


class Budget:
    """One time limit for every call of a run, with room between the calls for the sessions at work.

    The models are shared with live decisions. One call runs at a time, and the next one waits as long as the last
    one took. A live prompt that got its lessons late ends the run.
    """

    def __init__(self, seconds, is_busy=None, clock=time.monotonic, sleep=time.sleep):
        self.clock, self.sleep, self.is_busy = clock, sleep, is_busy
        self.ends, self.next_look, self.rest = clock() + seconds, clock(), 0.0
        self.last = 0.0

    def left(self):
        left = self.ends - self.clock()
        if left <= 0:
            raise Unavailable("The time budget ran out before every lesson was scored")
        return left

    def wait(self):
        """Call before every request to a model. Gives the seconds that are left."""
        if self.is_busy and self.clock() >= self.next_look:
            if self.is_busy():
                raise Busy("Live prompts got their lessons late in the last two minutes")
            self.next_look = self.clock() + LOOK_EVERY
        if self.rest:
            self.sleep(self.rest)
        return self.left()

    def took(self, seconds):
        self.last, self.rest = seconds, min(seconds, LONGEST_REST)


def local(url):
    """Only an address of this machine may see the words of a request."""
    parts = urlsplit(url)
    host = parts.hostname or ""
    try:
        is_local = ipaddress.ip_address(host).is_loopback
    except ValueError:
        is_local = False
    if parts.scheme != "http" or not is_local or parts.username or parts.path.strip("/") or parts.query:
        raise Unavailable("A scorer must be a plain http address of this machine, such as http://127.0.0.1:11435")
    return host, parts.port or 80


def ask(url, path, budget, body=None):
    # A direct connection: urllib would honour a proxy setting and follow a redirect off this machine.
    host, port = local(url)
    connection = http.client.HTTPConnection(host, port, timeout=min(budget.wait(), 30))
    started = budget.clock()
    try:
        data = None if body is None else json.dumps(body).encode()
        connection.request("GET" if data is None else "POST", path, data, {"Content-Type": "application/json"})
        response = connection.getresponse()
        if response.status != 200:
            raise Unavailable(f"The local model server answered {response.status}")
        return json.loads(response.read())
    except (OSError, http.client.HTTPException, ValueError) as exc:
        raise Unavailable(f"The local model server did not answer: {type(exc).__name__}") from exc
    finally:
        connection.close()
        budget.took(budget.clock() - started)


def finite(values, expected):
    if len(values) != expected or not all(isinstance(v, (int, float)) and math.isfinite(v) for v in values):
        raise Unavailable("A scorer did not give one finite number per lesson")
    return [float(v) for v in values]


class CrossEncoder:
    """Mike's local reranker. `whole` reads the whole request and what came before it, not Mike's 600 characters."""

    def __init__(self, budget, url=RERANKER, whole=False, model=None):
        self.budget, self.url, self.whole = budget, url, whole
        self.name = "cross_encoder_whole" if whole else "cross_encoder"
        self.model = model or self.identify()
        self.seconds = []

    def identify(self):
        """The file that is loaded, by its content. A server that names no file here cannot be reported on."""
        served = ask(self.url, "/v1/models", self.budget).get("data") or [{}]
        path = Path(str(served[0].get("id") or ""))
        if "rerank" not in path.name.lower() or not path.is_absolute() or not path.is_file():
            raise Unavailable("The server at the reranker's address does not serve a local reranker file")
        with path.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        return {"file": path.name, "sha256": digest}

    def query(self, task, before):
        if not self.whole:
            return task[:MIKE_QUERY_CHARS]
        return "\n\n".join((task, *before))[:WHOLE_QUERY_CHARS]

    def score(self, task, texts, before=()):
        if not 0 < len(texts) <= MOST_LESSONS:
            raise Unavailable("One request has too many lessons, or none")
        most = WHOLE_DOCUMENT_CHARS if self.whole else MIKE_DOCUMENT_CHARS
        body = {"model": "bge-reranker-v2-m3", "query": self.query(task, before),
                "documents": [text[:most] for text in texts]}
        results = ask(self.url, "/v1/rerank", self.budget, body).get("results") or []
        self.seconds.append(self.budget.last)
        if sorted(r.get("index", -1) for r in results) != list(range(len(texts))):
            raise Unavailable("The reranker did not score each lesson once")
        by_index = {r["index"]: r.get("relevance_score") for r in results}
        return finite([by_index[i] for i in range(len(texts))], len(texts))


class PromptMatch:
    """Mike's prompt_match: the cosine of the request's and the lesson's vectors, from Mike's embedding model."""
    name = "prompt_match"
    model = "embeddinggemma"
    prefix = "title: none | text: "

    def __init__(self, budget, url=EMBEDDER):
        self.budget, self.url, self.known, self.seconds = budget, url, {}, []

    def vectors(self, texts):
        new = [t for t in dict.fromkeys(texts) if t not in self.known]
        if new:
            data = ask(self.url, "/v1/embeddings", self.budget,
                       {"model": self.model, "input": [self.prefix + t for t in new]}).get("data") or []
            self.seconds.append(self.budget.last)
            if len(data) != len(new):
                raise Unavailable("The embedder did not give one vector per text")
            for text, row in zip(new, data, strict=True):
                vector = finite(row.get("embedding") or [], 768)
                length = math.hypot(*vector)
                if not length:
                    raise Unavailable("The embedder gave an empty vector")
                self.known[text] = [v / length for v in vector]
        return [self.known[t] for t in texts]

    def score(self, task, texts, before=()):
        asked, *lessons = self.vectors([task, *texts])
        return finite([math.sumprod(asked, lesson) for lesson in lessons], len(texts))
