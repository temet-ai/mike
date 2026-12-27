import json
import os
import pathlib
import stat
import subprocess
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

from observing import analysis, capture, contract, notebook, seal, verdict

SCRIPT = pathlib.Path(__file__).with_name("observe")
OWN = "00000000-0000-4000-8000-000000000001"
OTHER = "00000000-0000-4000-8000-000000000002"
PRIVATE = "please rebuild the green boat before the harbour closes tonight"
CLOSING = "the hull is dry and both oars were painted yesterday morning"
FINE = {
    "author_known": True, "author_excluded": False, "same_project": True, "turn_found": True, "turn_closed": True,
    "turn_excluded": False, "is_subagent": False, "has_prompt": True, "has_closing": True, "opened_by": "operator",
    "prompt_kind": "genuine", "session": OTHER, "item_found": True, "item_excluded": False, "is_mismatched": False,
    "point": "turn_judge", "variant": "v", "axis": "delivery", "question_key": "delivery", "target_type": "choice",
    "options": ["accepted", "corrected"], "left_out_by": None, "origin": "live", "mode": "on",
    "eligibility": "eligible", "has_inputs": True, "decided_at": "2026-12-20T10:00:00+00:00", "has_session": True,
    "same_session": True, "is_recorded": True, "starts_later": False, "was_at_work": False, "is_the_reply": False,
    "was_asked": True, "is_past_hold": False, "is_reserved": False, "is_settled": False, "settled_as": None,
}
NO_ITEM = {**FINE, "point": None, "axis": None, "variant": None, "target_type": None, "options": None, "decided_at": None}


def observation(item=1, turn=10, target="accepted", **more):
    one = {"item_id": item, "turn_id": turn, "basis": "prompt", "target": target,
           "reason": "The reply moves on to unrelated work", "facts": {"situation": "handoff"}, **more}
    return {key: value for key, value in one.items() if value is not ...}


def document(*observations, question="What did the reply make of the turn?"):
    return {"version": 1, "question": question, "observations": list(observations)}


class Contract(unittest.TestCase):
    def faults(self, data):
        return " | ".join(contract.note_faults(data))

    def test_a_contract_document_and_a_research_observation_pass(self):
        self.assertEqual(self.faults(document(observation(), observation(item=..., target=None, facts=...))), "")

    def test_each_departure_from_the_contract_is_named(self):
        cases = {
            "unknown field 'extra'": {**document(observation()), "extra": 1},
            "version must be 1": {**document(observation()), "version": True},
            "question must be text": document(observation(), question="  "),
            "the most is 240": document(observation(), question="q" * 241),
            "at least one observation": document(),
            "101 observations": document(*(observation(item=n) for n in range(1, 102))),
            "same item as observation 1": document(observation(), observation(turn=11)),
            "same observation as observation 1": document(observation(item=...), observation(item=...)),
            "turn_id is missing": document(observation(turn=...)),
            "target is missing": document(observation(target=...)),
            "unknown field 'note'": document(observation(note="x")),
            "item_id must be": document(observation(item="1")),
            "item_id must be a": document(observation(item=None)),
            "turn_id must be": document(observation(turn=True)),
            "basis must be": document(observation(basis="tool")),
            "target must be text": document(observation(target=True)),
            "reason must be text": document(observation(reason="")),
            "the most is 512": document(observation(reason="a " * 256 + "b")),
            "a line break": document(observation(reason="one\ntwo")),
            "facts must be an object": document(observation(facts=["a"])),
            "fact a must be text": document(observation(facts={"a": {"b": 1}})),
            "fact b must be text": document(observation(facts={"b": None})),
            "fact c must be text": document(observation(facts={"c": 1e300})),
            "a key is a letter": document(observation(facts={"a b": 1})),
        }
        for fault, data in cases.items():
            with self.subTest(fault):
                self.assertIn(fault, self.faults(data))

    def test_private_identifiers_are_refused_in_every_text_field(self):
        for text in ("wrote to ann@example.com", "see https://example.com/x", "edited /home/ann/x", "in ~/notes",
                     "session 00000000-0000-4000-8000-000000000001", "call +27 82 555 0101", "host 10.0.0.7",
                     "key sk-abcdefghijk", "asked @ann"):
            for data in (document(observation(reason=text)), document(observation(facts={"a": text})),
                         document(observation(), question=text)):
                with self.subTest(text=text):
                    self.assertIn("holds", self.faults(data))

    def test_plain_reasons_with_numbers_and_slashes_pass(self):
        for text in ("Asked for 3 of 14 changes on 2026-12-20", "and/or a yes/no answer", "ran 1200 tests in 4.5 s"):
            with self.subTest(text):
                self.assertEqual(self.faults(document(observation(reason=text))), "")

    def test_json_that_can_be_read_two_ways_is_refused(self):
        for text in ('{"version": 1, "version": 1}', '{"version": NaN}', "", "{", "[" * 100_000):
            with self.subTest(text[:20]), self.assertRaises(contract.Refused):
                contract.read(text)

    def test_observations_a_line_need_a_question(self):
        lines = "\n".join(json.dumps(observation(item=n)) for n in (1, 2))
        self.assertEqual(contract.read(lines, "Why?"), document(observation(item=1), observation(item=2), question="Why?"))
        with self.assertRaisesRegex(contract.Refused, "--question"):
            contract.read(lines)
        with self.assertRaisesRegex(contract.Refused, "differs"):
            contract.read(json.dumps(document(observation())), "Another?")

    def test_a_whole_float_equals_the_integer_postgres_gives_back(self):
        self.assertEqual(contract.canonical({"a": [1e2, True]}), contract.canonical({"a": [100, True]}))
        self.assertNotEqual(contract.canonical(1), contract.canonical(True))

    def test_words_taken_from_the_turn_are_found(self):
        source = contract.runs(PRIVATE), contract.words(PRIVATE)
        for text, fields in (("They said: Rebuild the GREEN boat before the harbour closes", ["reason"]),
                             ('Asked to fix the "green boat" first', ["reason"]),
                             ("Asked for urgent work on a boat", [])):
            with self.subTest(text):
                self.assertEqual(contract.quotes(observation(reason=text), *source), fields)
        self.assertEqual(contract.quotes(observation(facts={"a": "`green boat`"}), *source), ["fact a"])
        copied = "rebuild_the_green_boat_before_the_harbour"
        self.assertEqual(contract.quotes(observation(facts={copied: 1}), *source), ["a fact's name"])

    def test_a_target_may_repeat_the_turn_only_when_mike_offered_it(self):
        source = contract.runs(PRIVATE), contract.words(PRIVATE)
        self.assertEqual(contract.quotes(observation(target=PRIVATE), *source), ["target"])
        self.assertEqual(contract.quotes(observation(target=PRIVATE), *source, [PRIVATE]), [])
        self.assertEqual(contract.quotes(observation(target=None), *source), [])


class Verdict(unittest.TestCase):
    def judged(self, one=None, **changed):
        return verdict.judge(one or observation(), {**FINE, **changed})

    def test_a_sound_citation_is_a_label(self):
        self.assertEqual(self.judged(), ("label", []))

    def test_an_abstention_and_a_turn_without_an_item_never_are(self):
        self.assertEqual(self.judged(observation(target=None))[0], "abstains")
        self.assertEqual(verdict.judge(observation(item=...), NO_ITEM)[0], "research")

    def test_what_cannot_be_cited_is_refused(self):
        for changed in ({"turn_found": False}, {"turn_closed": False}, {"turn_excluded": True}, {"is_subagent": True},
                        {"has_prompt": False}, {"author_known": False}, {"author_excluded": True}, {"same_project": False},
                        {"item_found": False}, {"item_excluded": True}, {"options": None}, {"target_type": "score"},
                        {"options": ["other"]}, {"target_type": "yes_no"}, {"has_session": False}, {"same_session": False},
                        {"is_mismatched": True}, {"is_recorded": False}):
            with self.subTest(changed):
                use, why = self.judged(**changed)
                self.assertEqual(use, "refused")
                self.assertTrue(why)

    def test_a_turn_belongs_by_record_by_time_or_as_the_reply(self):
        loose = {"is_recorded": False}
        self.assertEqual(self.judged(**loose, starts_later=True)[0], "label")
        self.assertEqual(self.judged(**loose, was_at_work=True)[0], "label")
        for axis in ("reaction", "finds_fault"):
            self.assertEqual(self.judged(axis=axis, starts_later=True)[0], "refused")
            self.assertEqual(self.judged(axis=axis, **loose, is_the_reply=True)[0], "label")
            self.assertEqual(self.judged(observation(basis="closing"), axis=axis, is_the_reply=True)[0], "refused")
        self.assertEqual(self.judged(observation(basis="closing"), **loose, is_the_reply=True)[0], "refused")

    def test_only_the_source_turn_can_establish_a_lessons_audience(self):
        point = "lesson_audience"
        self.assertEqual(self.judged(point=point)[0], "label")
        for other in ("starts_later", "was_at_work", "is_the_reply"):
            use, faults = self.judged(point=point, is_recorded=False, **{other: True})
            self.assertEqual(use, "refused")
            self.assertIn("revision", faults[0])

    def test_what_may_not_train_is_only_compared(self):
        for changed in ({"is_settled": True}, {"is_reserved": True}, {"has_inputs": False}, {"left_out_by": "limit"},
                        {"origin": "backfill"}, {"mode": "shadow"}, {"eligibility": "policy_skip"}, {"was_asked": False}):
            with self.subTest(changed):
                self.assertEqual(self.judged(**changed)[0], "comparison")

    def test_an_old_kept_back_lesson_needs_no_stored_inputs(self):
        old = {"is_past_hold": True, "origin": "backfill", "has_inputs": False}
        self.assertEqual(self.judged(**old)[0], "label")
        self.assertEqual(self.judged(**old, is_settled=True)[0], "comparison")


class Database(unittest.TestCase):
    def test_nothing_a_caller_types_reaches_the_query_as_sql(self):
        hostile = "x'; DROP TABLE decisions.items; -- $(b) \\q :a"
        bound = capture.bind("SELECT $(a), $(b), $(c), $(d)", {"a": hostile, "b": 7, "c": None, "d": [hostile]})
        self.assertNotIn("DROP", bound)
        self.assertRegex(bound, r"\ASELECT convert_from\(decode\('[0-9a-f]+', 'hex'\), 'UTF8'\), \(7\), NULL, "
                                r"convert_from\(decode\('[0-9a-f]+', 'hex'\), 'UTF8'\)::jsonb\Z")

    def test_a_forgotten_or_unused_value_is_an_error(self):
        with self.assertRaises(KeyError):
            capture.bind("SELECT $(a)", {})
        with self.assertRaises(ValueError):
            capture.bind("SELECT 1", {"a": 1})

    def test_every_query_only_reads(self):
        for path in capture.QUERIES.glob("*.sql"):
            with self.subTest(path.name):
                self.assertNotRegex(path.read_text().upper(), r"\b(INSERT|UPDATE|DELETE|TRUNCATE|ALTER|DROP|CREATE|GRANT)\b")
        self.assertIn("default_transaction_read_only=on", " ".join(capture.PSQL))
        self.assertIn("mike_adhoc", capture.PSQL)


class Mike(BaseHTTPRequestHandler):
    def do_GET(self):
        self.answer()

    do_POST = do_PATCH = do_GET

    def answer(self):
        size = int(self.headers.get("content-length") or 0)
        body = json.loads(self.rfile.read(size)) if size else None
        found = self.server.serve(self.command, urlsplit(self.path), body)
        status, answer = found if isinstance(found, tuple) else (200, found)
        data = json.dumps(answer).encode()
        self.send_response(status)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


class Notebooks(ThreadingHTTPServer):
    """As much of mike's notes API as observe uses."""
    daemon_threads = True

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Mike)
        self.notes, self.changes, self.refusal = [], [], None
        threading.Thread(target=self.serve_forever, args=(0.005,), daemon=True).start()

    def serve(self, method, address, body):
        query = {key: values[0] for key, values in parse_qs(address.query).items()}
        if address.path == "/api/codex/session":
            return {"session_id": OTHER} if query == {"thread_id": "thread & one"} else (404, {"message": "unresolved"})
        _, _, _, session, _, *rest = address.path.split("/")
        own = [note for note in self.notes if note["session"] == session]
        if method == "GET":
            kept = [note for note in own if query.get("status") in (None, note["status"])
                    and note["kind"] == query["kind"] and query.get("tag", contract.TAG) in note["tags"]]
            return kept[int(query["offset"]):][:int(query["limit"])]
        if self.refusal:
            return self.refusal
        self.changes.append((method, session, body))
        if method == "POST":
            self.notes.append({**body, "session": session, "note_uuid": f"{len(self.notes) + 1:08d}-0000-4000-8000-000000000000"})
            return self.notes[-1]
        note = next(note for note in own if note["note_uuid"] == rest[0])
        note.update(body)
        return note

    def __exit__(self, *_):
        self.shutdown()
        self.server_close()


class WithMike(unittest.TestCase):
    def setUp(self):
        self.mike = self.enterContext(Notebooks())
        folder = self.enterContext(tempfile.TemporaryDirectory())
        self.enterContext(patch.dict(os.environ, {
            "MIKE_INSPECT_URL": f"http://127.0.0.1:{self.mike.server_port}", "XDG_RUNTIME_DIR": folder,
            "CLAUDE_CODE_SESSION_ID": OWN, "CODEX_THREAD_ID": ""}))


class Notebook(WithMike):
    def test_a_note_is_written_as_the_contract_says(self):
        data = document(observation())
        self.assertEqual(notebook.record(OWN, data)["recorded"], 1)
        self.assertEqual(self.mike.changes, [("POST", OWN, {
            "kind": "decision_observations", "status": "done", "tags": ["decision-evidence"],
            "title": "Observations: What did the reply make of the turn?", "data": data})])

    def test_recording_again_writes_only_what_is_new(self):
        first = notebook.record(OWN, document(observation()))
        again = notebook.record(OWN, document(observation()))
        self.assertEqual((again["recorded"], again["already_recorded"], again["standing_notes"]), (0, 1, first["notes"]))
        more = notebook.record(OWN, document(observation(), observation(item=2)))
        self.assertEqual((more["recorded"], more["already_recorded"]), (1, 1))
        self.assertEqual(self.mike.changes[-1][2]["data"]["observations"], [observation(item=2)])

    def test_a_long_list_becomes_notes_of_a_hundred_and_resumes_after_a_failure(self):
        data = document(*(observation(item=n) for n in range(1, 251)))
        done = notebook.record(OWN, data)
        self.assertEqual([len(note["data"]["observations"]) for note in self.mike.notes], [100, 100, 50])
        self.assertEqual((done["recorded"], len(done["notes"])), (250, 3))
        self.mike.notes.pop(1)
        self.assertEqual(notebook.record(OWN, data)["recorded"], 100)

    def test_the_same_notebook_cannot_say_two_things_about_an_item(self):
        note = notebook.record(OWN, document(observation()))["notes"][0]
        other = document(observation(target="corrected"), question="Asked in other words?")
        with self.assertRaisesRegex(contract.Refused, note):
            notebook.record(OWN, other)
        self.assertEqual(notebook.withdraw(OWN, note)["status"], "cancelled")
        self.assertEqual(notebook.record(OWN, other)["recorded"], 1)

    def test_withdrawing_twice_changes_a_note_once_and_never_another_sessions(self):
        note = notebook.record(OWN, document(observation()))["notes"][0]
        with self.assertRaisesRegex(notebook.Failed, "no observations note"):
            notebook.withdraw(OTHER, note)
        self.assertEqual(notebook.withdraw(OWN, note), notebook.withdraw(OWN, note))
        self.assertEqual([method for method, *_ in self.mike.changes], ["POST", "PATCH"])
        self.assertEqual(self.mike.changes[1][2], {"status": "cancelled"})

    def test_two_writers_of_one_notebook_record_an_observation_once(self):
        data = document(observation())
        writers = [threading.Thread(target=notebook.record, args=(OWN, data)) for _ in range(4)]
        for writer in writers:
            writer.start()
        for writer in writers:
            writer.join()
        self.assertEqual(len(self.mike.notes), 1)

    def test_a_note_stored_differently_is_reported(self):
        with patch.object(self.mike, "serve", side_effect=lambda method, *_: [] if method == "GET" else {
                "note_uuid": "n", "status": "done", "data": {}}):
            with self.assertRaisesRegex(notebook.Failed, "differently"):
                notebook.record(OWN, document(observation()))

    def test_a_refusal_is_given_in_mikes_words(self):
        self.mike.refusal = 503, {"error": "persistence_disabled", "message": "mike has no database"}
        with self.assertRaisesRegex(notebook.Failed, "HTTP 503.*mike has no database"):
            notebook.record(OWN, document(observation()))

    def test_the_caller_is_the_codex_thread_before_an_inherited_claude_session(self):
        self.assertEqual(notebook.caller(), OWN)
        with patch.dict(os.environ, {"CODEX_THREAD_ID": "thread & one"}):
            self.assertEqual(notebook.caller(), OTHER)
        with patch.dict(os.environ, {"CODEX_THREAD_ID": "unknown"}):
            with self.assertRaisesRegex(notebook.Unresolved, "unresolved"):
                notebook.caller()
        with patch.dict(os.environ, {"CLAUDE_CODE_SESSION_ID": ""}):
            self.assertIsNone(notebook.caller())

    def test_any_session_can_be_read_and_only_the_callers_own_written(self):
        self.assertEqual((notebook.reader(OTHER), notebook.reader(None)), (OTHER, OWN))
        self.assertEqual((notebook.writer(OWN), notebook.writer(None)), (OWN, OWN))
        with self.assertRaisesRegex(notebook.Failed, "only in its own notebook"):
            notebook.writer(OTHER)
        with patch.dict(os.environ, {"CODEX_THREAD_ID": "thread & one"}):
            self.assertEqual(notebook.writer(OTHER), OTHER)
            with self.assertRaisesRegex(notebook.Failed, "only in its own notebook"):
                notebook.writer(OWN)
        for read in (notebook.reader, notebook.writer):
            with self.assertRaisesRegex(notebook.Failed, "full UUID"):
                read("47884b8a")

    def test_a_named_session_is_written_only_while_nobody_knows_the_caller(self):
        with patch.dict(os.environ, {"CLAUDE_CODE_SESSION_ID": ""}):
            self.assertEqual(notebook.writer(OTHER), OTHER)
            with self.assertRaisesRegex(notebook.Failed, "no session is known"):
                notebook.writer(None)
        with patch.dict(os.environ, {"CODEX_THREAD_ID": "unknown"}):
            self.assertEqual(notebook.writer(OTHER), OTHER)
            with self.assertRaises(notebook.Unresolved):
                notebook.writer(None)

    def test_a_failed_lookup_is_not_an_unknown_caller(self):
        with patch.dict(os.environ, {"CODEX_THREAD_ID": "thread & one"}), \
                patch.object(self.mike, "serve", return_value=(500, {"message": "lookup failed"})):
            with self.assertRaisesRegex(notebook.Failed, "lookup failed"):
                notebook.writer(OTHER)


def answers(observed, turns=None, accepted=None):
    """Stands in for the database: facts by item, texts by turn, and the pairs mike accepted."""
    def ask(name, **values):
        if name == "facts":
            return [{**FINE, **(NO_ITEM if one["item_id"] is None else observed.get(one["item_id"], {})), "n": one["n"]}
                    for one in values["observations"]]
        if name == "texts":
            return [{"turn_id": turn, "prompt": (turns or {}).get(turn, ""), "closing": None} for turn in values["turns"]]
        if name == "accepted":
            return [] if accepted is None else [{"view": True}, *({"note": note, "item_id": item} for note, item in accepted)]
        raise AssertionError(name)
    return ask


def stored(number, *observations, question="Q", author=OWN):
    return {"note": f"note-{number}", "author": author, "status": "done", "recorded_at": "2026-12-27T10:00:00+00:00",
            "updated_at": "2026-12-27T10:00:00+00:00", "data": document(*observations, question=question)}


class Analysis(unittest.TestCase):
    def rows(self, *notes, **about):
        with patch.object(capture, "ask", answers(**{"observed": {}, **about})):
            return analysis.rows(notes)

    def test_counts_follow_any_fact_without_new_code(self):
        found, _ = self.rows(stored(1, observation(1, facts={"stage": "early", "tries": 1}),
                                    observation(2, target="corrected", facts={"stage": "late", "tries": 3}),
                                    observation(3, target=None, facts={"stage": "late", "tries": 5}),
                                    observation(item=..., facts={"stage": "late"})))
        lines = analysis.stats(found, ["fact.stage"])
        self.assertEqual([(line["fact.stage"], line["observations"], line["items"], line["uses"]) for line in lines],
                         [("late", 3, 2, {"label": 1, "abstains": 1, "research": 1}), ("early", 1, 1, {"label": 1})])
        for text, items in (("fact.tries>1", [2, 3]), ("fact.tries<=1", [1]), ("target=null", [3]),
                            ("fact.stage~LAT", [2, 3, None]), ("point!=turn_judge", [None]), ("use=label", [1, 2])):
            with self.subTest(text):
                self.assertEqual([row["item_id"] for row in found if analysis.condition(text)(row)], items)

    def test_evidence_must_reach_a_fit_before_it_counts_as_fitted(self):
        sample = stored(1, observation(1), observation(2), observation(3))
        accepted = {("note-1", 1): {}, ("note-1", 2): {"example": 12},
                    ("note-1", 3): {"example": 13, "last_fit": 42}}
        with patch.object(analysis, "accepted_in", return_value=accepted):
            found, _ = self.rows(sample)
        self.assertTrue(all(row["accepted"] for row in found))
        self.assertEqual([row["collected"] for row in found], [False, True, True])
        self.assertEqual([row["fitted"] for row in found], [False, False, True])
        self.assertEqual([row["last_fit"] for row in found], [None, None, 42])

    def test_an_unknown_dimension_or_condition_is_named(self):
        for text in ("colour=red", "nonsense", "fact.=1"):
            with self.subTest(text), self.assertRaises(analysis.Unknown):
                analysis.condition(text)
        with self.assertRaises(analysis.Unknown):
            analysis.stats([{}], ["colour"])

    def test_notes_that_contradict_each_other_are_no_labels(self):
        found, _ = self.rows(stored(1, observation(1), observation(2)),
                             stored(2, observation(1, target="corrected"), observation(2, target=None), author=OTHER))
        self.assertEqual([row["use"] for row in found], ["conflicting", "label", "conflicting", "abstains"])

    def test_a_refused_citation_contradicts_nothing(self):
        found, _ = self.rows(stored(1, observation(1)), stored(2, observation(1, turn=11, target="gone"), author=OTHER))
        self.assertEqual([row["use"] for row in found], ["label", "refused"])

    def test_broken_notes_are_counted_and_left_out(self):
        broken = {**stored(1), "data": {"version": 2}}
        found, count = self.rows(broken, stored(2, observation()))
        self.assertEqual((len(found), count), (1, 1))

    def test_rows_say_whether_mike_took_them_and_whether_proof_agrees(self):
        proven = {1: {"is_settled": True, "settled_as": "corrected"}}
        found, _ = self.rows(stored(1, observation(1), observation(2)), observed=proven, accepted=[("note-1", 2)])
        self.assertEqual([(row["use"], row["accepted"], row["agrees_with_proof"]) for row in found],
                         [("comparison", False, False), ("label", True, None)])
        self.assertIsNone(self.rows(stored(1, observation(1)))[0][0]["accepted"])

    def test_only_items_with_one_agreed_target_are_done(self):
        self.assertEqual(analysis.agreed_on([{"item_id": 3, "targets": ["true"]}, {"item_id": 1, "targets": ["false"]},
                                             {"item_id": 2, "targets": ["false", "true"]}]), [1, 3])
        self.assertEqual(analysis.agreed_on([]), [])

    def test_questions_list_the_facts_that_can_be_asked_for(self):
        found, _ = self.rows(stored(1, observation(1), observation(2)), stored(2, observation(3), question="R"))
        listed = analysis.questions(found)
        self.assertEqual([(one["question"], one["observations"], one["facts"]) for one in listed],
                         [("Q", 2, {"situation": {"handoff": 2}}), ("R", 1, {"situation": {"handoff": 1}})])


PSQL = '''#!/usr/bin/env python3
import json, os, pathlib, sys
sql = sys.stdin.read()
folder = pathlib.Path(os.environ["FAKE_FOLDER"])
(folder / "sql").write_text(sql)
if "jsonb_agg(DISTINCT v.target)" in sql:
    sys.exit(print(*map(json.dumps, json.loads((folder / "observed").read_text())), sep="\\n"))
if (folder / "fails").exists():
    sys.exit("psql:<stdin>:9: ERROR:  canceling statement due to statement timeout")
facts = json.loads((folder / "facts").read_text())
if "g.author" in sql:
    print(*(json.dumps({**facts, "n": n}) for n in range(json.loads((folder / "count").read_text()))), sep="\\n")
elif "'closing', left(" in sql and "said.answer" in sql and "opportunity_id" not in sql:
    print(json.dumps({"turn_id": 10, "prompt": (folder / "text").read_text(), "closing": (folder / "closing").read_text()}))
'''


class Command(WithMike):
    """The command itself, with a stand-in for psql and for mike."""

    def setUp(self):
        super().setUp()
        self.folder = pathlib.Path(self.enterContext(tempfile.TemporaryDirectory()))
        psql = self.folder / "psql"
        psql.write_text(PSQL)
        psql.chmod(psql.stat().st_mode | stat.S_IXUSR)
        self.enterContext(patch.dict(os.environ, {"MIKE_OBSERVE_PSQL": str(psql), "FAKE_FOLDER": str(self.folder)}))
        self.put()

    def put(self, count=1, **changed):
        (self.folder / "facts").write_text(json.dumps({**FINE, **changed}))
        (self.folder / "count").write_text(str(count))
        (self.folder / "text").write_text(PRIVATE)
        (self.folder / "closing").write_text(CLOSING)
        (self.folder / "observed").write_text("[]")

    def run_script(self, *arguments, data=None):
        return subprocess.run([str(SCRIPT), *arguments], input=json.dumps(data) if data else "", text=True,
                              capture_output=True, timeout=30)

    def test_check_writes_nothing_and_record_writes_once(self):
        data = document(observation())
        checked = self.run_script("check", "-", data=data)
        self.assertEqual((checked.returncode, self.mike.changes), (0, []), checked.stderr)
        self.assertEqual(json.loads(checked.stdout)["uses"], {"label": 1})
        for new in (1, 0):
            done = self.run_script("record", "-", data=data)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(json.loads(done.stdout)["recorded"], new)
        self.assertEqual(len(self.mike.notes), 1)

    def test_a_refused_observation_stops_the_note_unless_the_rest_is_kept(self):
        self.put(count=2, turn_closed=False)
        data = document(observation(), observation(item=2))
        self.assertEqual(self.run_script("record", "-", data=data).returncode, 1)
        self.assertEqual(self.run_script("record", "-", "--keep-the-rest", data=data).returncode, 1)
        self.assertEqual(self.mike.changes, [])

    def test_the_rest_is_recorded_without_what_repeats_the_turn(self):
        self.put(count=2)
        data = document(observation(reason="Asked to rebuild the green boat before the harbour closes"), observation(item=2))
        refused = self.run_script("record", "-", data=data)
        self.assertEqual((refused.returncode, self.mike.changes), (1, []))
        self.assertIn("repeats the words of the turn", refused.stdout)
        kept = self.run_script("record", "-", "--keep-the-rest", data=data)
        self.assertEqual(kept.returncode, 0, kept.stderr)
        self.assertEqual(self.mike.notes[0]["data"]["observations"], [observation(item=2)])

    def test_no_text_of_a_note_repeats_either_half_of_the_turn(self):
        for words in (PRIVATE, CLOSING):
            for data in (document(observation(reason=words)), document(observation(facts={"a": words})),
                         document(observation(item=..., target=words)), document(observation(), question=words)):
                self.put(**({} if "item_id" in data["observations"][0] else NO_ITEM))
                with self.subTest(data=data):
                    done = self.run_script("record", "-", "--keep-the-rest", data=data)
                    self.assertEqual((done.returncode, self.mike.changes), (1, []))
                    self.assertIn("the words of", done.stdout + done.stderr)

    def test_the_draw_of_a_sample_belongs_to_its_decision(self):
        text = seal.close(1, "26b0d04dc9", "random", None, 0.5)
        for item, code, notes in ((2, 1, 0), (1, 0, 1)):
            done = self.run_script("record", "-", data=document(observation(item, facts={seal.FACT: text})))
            self.assertEqual((done.returncode, len(self.mike.notes)), (code, notes), done.stdout + done.stderr)

    def test_a_note_goes_only_in_the_callers_notebook(self):
        data = document(observation())
        for arguments in (("record", "-"), ("withdraw", "00000001-0000-4000-8000-000000000000")):
            done = self.run_script(*arguments, "--session", OTHER, data=data)
            self.assertEqual((done.returncode, self.mike.changes), (1, []))
            self.assertIn("only in its own notebook", done.stderr)
        checked = self.run_script("check", "-", "--session", OTHER, data=data)
        self.assertEqual((checked.returncode, json.loads(checked.stdout)["session"]), (0, OTHER), checked.stderr)
        with patch.dict(os.environ, {"CLAUDE_CODE_SESSION_ID": ""}):
            self.assertEqual(self.run_script("record", "-", "--session", OTHER, data=data).returncode, 0)
        self.assertEqual([session for _, session, _ in self.mike.changes], [OTHER])

    def test_queue_leaves_out_only_what_valid_notes_agree_on(self):
        for observed, left_out in (([], []), ([{"item_id": 5, "targets": ["true"]},
                                               {"item_id": 6, "targets": ["false", "true"]}], [5])):
            (self.folder / "observed").write_text(json.dumps(observed))
            done = self.run_script("queue", "lesson_supply")
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertIn(f"jsonb_array_elements({capture.literal(left_out)})", (self.folder / "sql").read_text())
        self.assertNotIn("session_notes", (capture.QUERIES / "queue.sql").read_text())

    def test_the_turns_words_are_never_printed(self):
        done = self.run_script("check", "-", "--all", data=document(observation(reason=PRIVATE)))
        self.assertEqual(done.returncode, 1)
        self.assertNotIn("harbour", done.stdout + done.stderr)

    def test_a_document_that_breaks_the_contract_asks_the_database_nothing(self):
        done = self.run_script("record", "-", data=document(observation(turn="10")))
        self.assertEqual((done.returncode, self.mike.changes), (1, []))
        self.assertIn("observation 1: turn_id", done.stderr)
        self.assertFalse((self.folder / "sql").exists())

    def test_a_database_failure_is_one_line_and_records_nothing(self):
        (self.folder / "fails").touch()
        done = self.run_script("record", "-", data=document(observation()))
        self.assertEqual((done.returncode, self.mike.changes), (1, []))
        self.assertEqual(len(done.stderr.splitlines()), 1)
        self.assertIn("statement timeout", done.stderr)

    def test_an_unknown_session_can_check_but_not_record(self):
        self.put(author_known=False, same_project=False)
        with patch.dict(os.environ, {"CLAUDE_CODE_SESSION_ID": ""}):
            checked = self.run_script("check", "-", data=document(observation()))
            self.assertEqual(checked.returncode, 0, checked.stderr)
            self.assertIn("not_checked", checked.stdout)
            done = self.run_script("record", "-", data=document(observation()))
        self.assertEqual((done.returncode, self.mike.changes), (1, []))
        self.assertIn("--session", done.stderr)

    def test_queue_and_context_ask_for_no_answer_of_mikes(self):
        for name in ("queue", "context", "facts", "turns"):
            sql = (capture.QUERIES / f"{name}.sql").read_text().replace("said.answer", "the_final_reply")
            with self.subTest(name):
                self.assertNotRegex(sql, r"attempt_answers|\banswer\b|\baction\b|probability|turn_verdicts|judge_model")

    def test_help_and_wrong_use(self):
        self.assertEqual(self.run_script("--help").returncode, 0)
        self.assertEqual(self.run_script("queue").returncode, 2)
        self.assertEqual(self.run_script("queue", "turn_judge", "--limit", "0").returncode, 2)
        self.assertEqual(self.run_script("stats", "--by", "colour").returncode, 2)


if __name__ == "__main__":
    unittest.main()
