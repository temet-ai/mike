import contextlib
import hashlib
import io
import json
import tempfile
import threading
import unittest
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from unittest.mock import patch

from lesson_pairs import compare, evidence, measure, scorers
from lesson_pairs.evidence import Unavailable

START = datetime(2026, 12, 1, tzinfo=timezone.utc)
POLICY = {"min_test_groups": 2, "min_class_examples": 1, "min_gain": 0.02}
PRIVATE = "rebuild the green boat before the harbour closes"


def lesson(number, action="held", text=None, stands=True):
    return {"lesson": number, "text": text or f"lesson {number}", "action": action, "stands": stands}


def outcome(number, applied, arm="withheld", action="held", known=None, own=None, **more):
    return {"id": own or number, "lesson": number, "arm": arm, "action": action, "applied": applied,
            "decided_at": START.isoformat(), "known_at": known or START.isoformat(), "revision": 1, **more}


def decision(key, day, candidates, settled, family=None, task=PRIVATE):
    at = (START + timedelta(days=day)).isoformat()
    settled = [{**s, "known_at": at if s["known_at"] == START.isoformat() else s["known_at"]} for s in settled]
    return {"request": f"r{key}", "family": family or f"session:{key}", "asked_at": at, "task": task,
            "earlier_ask": None, "last_action": None, "candidates": candidates, "settled": settled}


def lines(*rows, left_out=(), policy=POLICY):
    count = sum(len(r["settled"]) for r in rows) + sum(w["cases"] for w in left_out)
    return [{"policy": policy, "evidence": count, "left_out": list(left_out)}, *rows]


def world(count=12):
    """Lessons with an odd number applied. One of each pair was sent, always the even one."""
    rows = []
    for n in range(count):
        odd, even = 2 * n + 1, 2 * n + 2
        rows.append(decision(n, n, [lesson(odd), lesson(even, "sent")], [
            outcome(odd, "true"), outcome(even, "false", "supplied", "sent")]))
    # The same the other way round, so that both arms have both answers.
    for n in range(count, 2 * count):
        odd, even = 2 * n + 1, 2 * n + 2
        rows.append(decision(n, n - count, [lesson(odd, "sent"), lesson(even)], [
            outcome(odd, "true", "supplied", "sent"), outcome(even, "false")]))
    return rows


def setUpModule():
    # The spread is drawn often enough for these made-up families, and in a tenth of the time.
    unittest.enterModuleContext(patch.object(measure, "DRAWS", 200))


class Scorer:
    model = "made up"

    def __init__(self, name, rule):
        self.name, self.rule, self.seconds, self.tasks = name, rule, [], []

    def score(self, task, texts, before=()):
        self.tasks.append(task)
        self.seconds.append(0.01)
        return [float(self.rule(int(text.split()[1]))) for text in texts]


def knows(name="knows"):
    return Scorer(name, lambda n: n % 2)


def wrong(name="wrong"):
    return Scorer(name, lambda n: -(n % 2))


def flat(name="flat"):
    return Scorer(name, lambda n: 0)


def run(rows, baseline, challengers, **more):
    return compare.run(baseline, challengers, load=lambda: evidence.build(lines(*rows, **more)))


class Cohort(unittest.TestCase):
    def test_a_decision_with_an_unreadable_candidate_is_left_out_with_a_reason(self):
        settled = [outcome(1, "true")]
        cohort = evidence.build(lines(
            decision(1, 0, [lesson(1), lesson(2, stands=False)], [outcome(1, "true", own=11)]),
            decision(2, 0, [lesson(1), {**lesson(2), "text": " "}], [outcome(1, "false", own=12)]),
            decision(3, 0, [lesson(1), lesson(2, action=None)], [outcome(1, "true", own=13)]),
            decision(4, 0, [lesson(1), lesson(2)], settled)))
        self.assertEqual([r.key for r in cohort.requests], ["r4"])
        self.assertEqual(dict(cohort.left_out), {
            ("withheld", "candidate_left_out", "true"): 1, ("withheld", "candidate_text_missing", "false"): 1,
            ("withheld", "candidate_fate_unknown", "true"): 1})

    def test_cases_that_vanish_without_a_reason_stop_the_comparison(self):
        given = lines(decision(1, 0, [lesson(1)], [outcome(1, "true")]))
        given[0]["evidence"] = 2
        with self.assertRaisesRegex(Unavailable, "neither compared nor explained"):
            evidence.build(given)

    def test_one_outcome_in_two_decisions_stops_the_comparison(self):
        row = decision(1, 0, [lesson(1)], [outcome(1, "true")])
        with self.assertRaisesRegex(Unavailable, "two decisions"):
            evidence.build(lines(row, {**row, "request": "r2"}))

    def test_an_outcome_that_is_neither_yes_nor_no_stops_the_comparison(self):
        with self.assertRaisesRegex(Unavailable, "neither yes nor no"):
            evidence.build(lines(decision(1, 0, [lesson(1)], [outcome(1, None)])))

    def test_the_digest_follows_the_words_and_the_answers(self):
        def digest(**change):
            return evidence.build(lines(decision(1, 0, [lesson(1)], [{**outcome(1, "true"), **change}]))).digest
        self.assertEqual(digest(), digest())
        self.assertNotEqual(digest(), digest(applied="false"))

    def test_a_new_case_that_is_left_out_is_no_new_evidence(self):
        row = decision(1, 0, [lesson(1)], [outcome(1, "true")])
        unreadable = decision(2, 0, [lesson(2, stands=False)], [outcome(2, "true")])
        why = {"arm": "supplied", "reason": "withdrawn", "answer": "true", "cases": 1}
        before = evidence.build(lines(row)).digest
        self.assertEqual(before, evidence.build(lines(row, unreadable, left_out=[why])).digest)
        self.assertNotEqual(before, evidence.build(lines(row, policy={**POLICY, "min_gain": 0.5})).digest)

    def test_a_database_fault_keeps_its_message_to_itself(self):
        class Done:
            returncode, stdout, stderr = 1, b"", PRIVATE.encode()
        with patch.object(evidence.subprocess, "run", return_value=Done), self.assertRaises(Unavailable) as caught:
            evidence.query("SELECT 1")
        self.assertNotIn(PRIVATE, str(caught.exception))


class Split(unittest.TestCase):
    def test_the_newest_week_is_held_out_and_development_owes_it_nothing(self):
        late = (START + timedelta(days=30)).isoformat()
        cohort = evidence.build(lines(
            decision(1, 0, [lesson(1)], [outcome(1, "true")]),
            decision(2, 1, [lesson(2)], [outcome(2, "true")], family="session:9"),
            decision(3, 2, [lesson(3)], [outcome(3, "false", known=late)]),
            decision(9, 20, [lesson(4)], [outcome(4, "false")])))
        test_from, development, held_out, dropped = compare.split(cohort)
        self.assertEqual(test_from, START + timedelta(days=13))
        self.assertEqual([r.key for r in development], ["r1"])
        self.assertEqual([r.key for r in held_out], ["r9"])
        self.assertEqual(dropped, {"family_is_held_out": 1, "known_too_late": 1})

    def test_the_challenger_is_chosen_without_the_held_out_part(self):
        good, bad = knows(), wrong()
        report = run(world(), flat(), [bad, good])
        self.assertEqual((report["challenger"], report["challenger_chosen_on"]), ("knows", "development"))
        development = report["development"]["support"]["cases"] // 2
        self.assertEqual(len(bad.tasks), development)
        self.assertGreater(len(good.tasks), development)

    def test_too_little_development_uses_the_first_challenger(self):
        report = run(world(3), flat(), [wrong(), knows()])
        self.assertEqual((report["challenger"], report["challenger_chosen_on"]), ("wrong", "default"))


class Measures(unittest.TestCase):
    def case(self, applied, score, arm="withheld", family="f", on_topic=False):
        return measure.Case(family, arm, applied, on_topic, {"s": score})

    def test_separation_counts_ties_as_half_and_never_pairs_the_arms(self):
        cases = [self.case(True, 1), self.case(False, 1), self.case(False, 0)]
        self.assertEqual(measure.separation(cases, "s"), 0.75)
        apart = [self.case(True, 0, "supplied"), self.case(False, 5, "withheld")]
        self.assertIsNone(measure.separation(apart, "s"))

    def test_hard_cases_are_the_lessons_on_topic_that_did_not_apply(self):
        cases = [self.case(True, 1), self.case(False, 1, on_topic=True), self.case(False, 1)]
        self.assertEqual(measure.slices(cases)["wrong_time"], cases[:2])

    def test_an_ordering_spends_no_more_than_the_decision_and_unsettled_lessons_stay_unknown(self):
        choice = measure.Choice("f", 2, {"a": [3, 2, 1, 0], "b": [0, 1, 2, 3]}, (True, True, False, False),
                                {0: False, 3: True})
        report = measure.at_budget([choice], "a", "b")
        self.assertEqual(report["sent"], {
            "recorded_decision": {"applied": 0, "did_not_apply": 1, "unknown": 1},
            "a": {"applied": 0, "did_not_apply": 1, "unknown": 1},
            "b": {"applied": 1, "did_not_apply": 0, "unknown": 1}})
        self.assertEqual((report["requests_ordered_differently"], report["net_gain_per_request"]), (1, 2))

    def test_one_family_has_no_interval_and_the_draws_repeat(self):
        cases = [self.case(n % 2 == 0, n % 3, family=f"f{n // 4}") for n in range(40)]

        def value(rows):
            return measure.separation(rows, "s")
        self.assertIsNone(measure.resampled(cases[:4], value))
        self.assertEqual(measure.resampled(cases, value), measure.resampled(cases[::-1], value))


class Verdict(unittest.TestCase):
    def test_a_challenger_that_knows_the_answer_beats_a_flat_baseline(self):
        report = run(world(), flat(), [knows()])
        self.assertEqual((report["verdict"], report["still_needed"]), ("challenger_better", []))
        self.assertEqual(report["held_out"]["separation"], {"flat": 0.5, "knows": 1.0})
        self.assertFalse(report["activates"])

    def test_a_challenger_that_is_wrong_is_reported_as_worse(self):
        self.assertEqual(run(world(), knows(), [wrong()])["verdict"], "challenger_worse")

    def test_the_same_order_shows_no_difference(self):
        self.assertEqual(run(world(), knows("one"), [knows("two")])["verdict"], "no_difference_shown")

    def test_thin_support_is_insufficient_however_good_the_challenger(self):
        report = run(world(), flat(), [knows()], policy={**POLICY, "min_class_examples": 20})
        self.assertEqual(report["verdict"], "insufficient")
        self.assertIn("more withheld lessons that applied", " ".join(report["still_needed"]))
        self.assertEqual(run(world(), flat(), [knows()], policy=None)["verdict"], "insufficient")

    def test_evidence_that_changes_during_a_run_stops_it(self):
        rows = world()
        reads = iter([lines(*rows), lines(*rows[1:])])
        with self.assertRaisesRegex(Unavailable, "changed during"):
            compare.run(flat(), [knows()], load=lambda: evidence.build(next(reads)))

    def test_the_report_holds_no_words_and_no_ids(self):
        report = json.dumps(run(world(), flat(), [knows()]))
        for private in (PRIVATE, "lesson 1", "session:", '"r1'):
            self.assertNotIn(private, report)


class Clock:
    def __init__(self):
        self.now, self.rests = 0, []

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.rests.append(seconds)


class Server(BaseHTTPRequestHandler):
    model, answer, status, asked = "", None, 200, []

    def do_GET(self):
        self.reply({"data": [{"id": self.model}]})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        type(self).asked.append(body)
        self.reply(type(self).answer(body))

    def reply(self, data):
        data = json.dumps(data).encode()
        self.send_response(self.status)
        self.send_header("Location", "http://example.com/")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


class Models(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = HTTPServer(("127.0.0.1", 0), Server)
        cls.thread = threading.Thread(target=cls.server.serve_forever, kwargs={"poll_interval": 0.01})
        cls.thread.start()
        cls.url = f"http://127.0.0.1:{cls.server.server_port}"

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.thread.join()
        cls.server.server_close()

    def setUp(self):
        Server.asked, Server.status = [], 200
        self.budget = scorers.Budget(30, sleep=lambda seconds: None)

    def encoder(self, **more):
        return scorers.CrossEncoder(self.budget, self.url, model={"file": "x"}, **more)

    def test_only_this_machine_may_read_the_words(self):
        for url in ("http://192.168.1.9:11435", "https://127.0.0.1:1", "http://localhost:1", "http://example.com",
                    "http://127.0.0.1@example.com", "http://127.0.0.1:1/elsewhere"):
            with self.subTest(url), self.assertRaises(Unavailable):
                scorers.local(url)
        self.assertEqual(scorers.local("http://127.0.0.1:11435"), ("127.0.0.1", 11435))

    def test_a_redirect_is_not_followed(self):
        Server.status, Server.answer = 302, staticmethod(lambda body: {})
        with self.assertRaisesRegex(Unavailable, "answered 302"):
            self.encoder().score("task", ["a"])

    def test_scores_return_in_the_order_of_the_lessons_within_the_limits(self):
        Server.answer = staticmethod(lambda body: {"results": [
            {"index": 1, "relevance_score": -2}, {"index": 0, "relevance_score": 3}]})
        self.assertEqual(self.encoder().score("t" * 5000, ["a" * 5000, "b"], ("before",)), [3.0, -2.0])
        self.assertEqual(self.encoder(whole=True).score("task", ["a" * 5000, "b"], ("before",)), [3.0, -2.0])
        clipped, whole = Server.asked
        self.assertEqual((len(clipped["query"]), len(clipped["documents"][0])), (600, 600))
        self.assertEqual((whole["query"], len(whole["documents"][0])), ("task\n\nbefore", 700))

    def test_a_missing_or_unusable_score_is_no_score(self):
        for results in ([], [{"index": 0, "relevance_score": 1}] * 2, [{"index": 0, "relevance_score": 1}],
                        [{"index": 0, "relevance_score": 1}, {"index": 1}]):
            Server.answer = staticmethod(lambda body, results=results: {"results": results})
            with self.subTest(results), self.assertRaises(Unavailable):
                self.encoder().score("task", ["a", "b"])

    def test_the_model_is_named_by_the_content_of_its_file(self):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "some-reranker.gguf"
            file.write_bytes(b"weights")
            Server.model = str(file)
            named = scorers.CrossEncoder(self.budget, self.url).model
            self.assertEqual(named, {"file": "some-reranker.gguf", "sha256": hashlib.sha256(b"weights").hexdigest()})
            Server.model = str(file.with_name("gone-reranker.gguf"))
            with self.assertRaisesRegex(Unavailable, "local reranker file"):
                scorers.CrossEncoder(self.budget, self.url)

    def test_prompt_match_is_the_cosine_and_embeds_each_text_once(self):
        def embed(body):
            return {"data": [{"embedding": [1.0, float("near" in t), *[0.0] * 766]} for t in body["input"]]}
        Server.answer = staticmethod(embed)
        match = scorers.PromptMatch(self.budget, self.url)
        near, far = match.score("near", ["near it", "far"])
        self.assertAlmostEqual(near, 1.0)
        self.assertAlmostEqual(far, 0.5**0.5)
        match.score("near", ["far"])
        self.assertEqual([len(b["input"]) for b in Server.asked], [3])

    def test_a_call_waits_as_long_as_the_last_one_took_and_a_spent_budget_stops(self):
        clock = Clock()
        budget = scorers.Budget(10, clock=clock, sleep=clock.sleep)
        budget.wait()
        for took, rest in ((0.2, 0.2), (30, scorers.LONGEST_REST)):
            budget.took(took)
            budget.wait()
            self.assertEqual(clock.rests[-1], rest)
        clock.now = 11
        with self.assertRaisesRegex(Unavailable, "time budget"):
            budget.wait()

    def test_a_late_live_prompt_ends_the_run_at_the_next_look(self):
        clock, late = Clock(), iter([False, True])
        budget = scorers.Budget(100, lambda: next(late), clock, clock.sleep)
        budget.wait()
        clock.now = scorers.LOOK_EVERY - 1
        budget.wait()
        clock.now = scorers.LOOK_EVERY
        with self.assertRaises(scorers.Busy):
            budget.wait()


class Command(unittest.TestCase):
    def call(self, *argv, given=None):
        out = io.StringIO()
        cohort = evidence.build(given or lines(*world()))
        with patch.object(compare.evidence, "load", return_value=cohort), \
                patch.object(compare.scorers, "ask", side_effect=AssertionError("a model was asked")), \
                contextlib.redirect_stdout(out):
            status = compare.main(argv)
        return status, json.loads(out.getvalue()), cohort

    def test_check_reports_support_and_wakes_no_model(self):
        status, report, _ = self.call("--check")
        self.assertEqual((status, report["state"], report["still_needed"]), (0, "checked", []))
        self.assertNotIn(PRIVATE, json.dumps(report))

    def test_the_same_evidence_is_not_compared_again(self):
        _, first, cohort = self.call("--check")
        status, report, _ = self.call("--unless", first["evidence_digest"])
        self.assertEqual((status, report["state"], report["evidence_digest"]), (0, "unchanged", cohort.digest))

    def test_thin_support_is_reported_without_scoring_when_asked_for(self):
        thin = lines(*world(), policy={**POLICY, "min_class_examples": 20})
        status, report, _ = self.call("--if-supported", given=thin)
        self.assertEqual((status, report["state"]), (0, "checked"))
        self.assertTrue(report["still_needed"])

    def test_a_run_that_makes_way_for_live_prompts_is_postponed(self):
        with patch.object(compare.scorers, "live_prompts_are_late", return_value=True), \
                patch.object(compare.scorers, "CrossEncoder", side_effect=lambda budget, *_, **__: budget.wait()):
            status, report, _ = self.call()
        self.assertEqual((status, report["state"]), (2, "postponed"))

    def test_nothing_to_compare_and_a_remote_model_exit_with_two(self):
        empty = lines(left_out=[{"arm": "supplied", "reason": "withdrawn", "answer": "true", "cases": 3}])
        for argv, given in ((["--check"], empty), (["--reranker", "http://example.com"], None)):
            with self.subTest(argv):
                status, report, _ = self.call(*argv, given=given)
                self.assertEqual((status, report["state"], report["activates"]), (2, "unavailable", False))


if __name__ == "__main__":
    unittest.main()
