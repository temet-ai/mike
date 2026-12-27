"""Prove revocation before export or reuse on a disposable Mike test database."""
import json
import secrets
import subprocess
from unittest.mock import patch

import artifacts
import cohort
import verified

ROOT = cohort.ROOT
CONTAINER = "mike-test-pg"
DB = "mike_reader_" + secrets.token_hex(8)
SQL = (ROOT / "manifest.sql").read_text()
TEST_BODY = SQL[SQL.index("SET LOCAL timezone"):].rstrip().removesuffix("COMMIT;")
assert "COMMIT;" not in TEST_BODY
LESSON, REACTION, CHECK, VERDICT, CORRECTION = range(1, 6)
RUNS = (LESSON, REACTION, CHECK, VERDICT, CORRECTION)


def query(sql, database=DB):
    settings = "PGOPTIONS=-c statement_timeout=5000 -c lock_timeout=2000"
    run = subprocess.run([
        "docker", "exec", "-i", "-e", settings, CONTAINER, "psql", "-XqAt", "-U", "postgres",
        "-v", "ON_ERROR_STOP=1", "-d", database,
    ], input=sql, text=True, stdout=subprocess.PIPE, check=True, timeout=40)
    return run.stdout.splitlines()


def revocations():
    for run in (LESSON, VERDICT):
        yield run, "UPDATE memory.lessons SET revision=revision+1"
        yield run, "UPDATE memory.lessons SET text='edited'"
        yield run, "DELETE FROM decisions.lesson_receipts"
        yield run, "DELETE FROM tools.uses"
    for run in (REACTION, CORRECTION):
        yield run, "UPDATE memory.reply_links SET said_as='neither'"
        yield run, "UPDATE memory.operator_turns SET user_prompt='changed' WHERE user_prompt='thanks'"
        yield run, "UPDATE memory.turn_facts SET prompt_kind='launcher' WHERE operator_turn_id IN " \
                   "(SELECT id FROM memory.operator_turns WHERE user_prompt LIKE 'blind check%')"
        yield run, "UPDATE requests.requests SET human_prompt='edited' WHERE human_prompt LIKE 'blind check%'"
        yield run, "INSERT INTO decisions.answers_shown SELECT item_id,'2025-01-07' FROM decisions.blind_checks"
        yield run, "UPDATE decisions.snapshots SET text_withdrawn_at=now()"
        yield run, "INSERT INTO eval.population_exclusions(session_id,operator_turn_id,reason,import_batch_id) " \
                   "SELECT session_id,id,'scratch_project',1 FROM memory.operator_turns WHERE user_prompt='thanks'"
    yield CHECK, "DELETE FROM tools.uses"
    yield CHECK, "DELETE FROM tools.results"
    yield CHECK, "DELETE FROM decisions.evidence"
    yield CHECK, "UPDATE memory.operator_turns SET final_assistant_text=''"
    yield VERDICT, "UPDATE decisions.learning_texts SET expires_at=now()"
    yield CORRECTION, """UPDATE decisions.snapshots SET state=state || '{"stage":"other"}'"""
    for run in (REACTION, CORRECTION, CHECK):
        yield run, "DELETE FROM memory.operator_turns WHERE user_prompt LIKE 'déjà%'"
        yield run, "DELETE FROM responses.stream_blocks WHERE content='before'"
        yield run, "INSERT INTO eval.population_exclusions(session_id,operator_turn_id,reason,import_batch_id) " \
                   "SELECT session_id,id,'scratch_project',1 FROM memory.operator_turns WHERE user_prompt LIKE 'déjà%'"
    yield CHECK, "UPDATE memory.operator_turns SET user_prompt='changed' WHERE user_prompt='do it'; " \
                 "UPDATE requests.requests SET human_prompt='changed' WHERE human_prompt='do it'"
    for run in RUNS:
        yield run, "UPDATE memory.turn_facts SET prompt_kind='launcher' WHERE operator_turn_id IN " \
                   "(SELECT id FROM memory.operator_turns WHERE user_prompt='do it')"
        yield run, "UPDATE memory.turn_facts SET reclassified_at=now()"
        yield run, "UPDATE memory.turn_facts SET prompt_kind='launcher'; " \
                   "UPDATE memory.operator_turns SET opened_by='launcher'"
        yield run, "UPDATE requests.requests SET human_prompt='edited' WHERE human_prompt='do it'"
        yield run, "DELETE FROM memory.operator_turns WHERE user_prompt='do it'"
        yield run, "UPDATE sessions.sessions SET kind='subagent'"
        yield run, "INSERT INTO projects.projects(project_path,display_name) VALUES ('test/other','other'); " \
                   "UPDATE sessions.sessions SET project_id=(SELECT id FROM projects.projects WHERE display_name='other')"
        yield run, "INSERT INTO eval.population_exclusions(session_id,reason,import_batch_id) " \
                   "SELECT id,'scratch_project',1 FROM sessions.sessions"
        yield run, "INSERT INTO eval.population_exclusions(session_id,operator_turn_id,reason,import_batch_id) " \
                   "SELECT session_id,id,'scratch_project',1 FROM memory.operator_turns WHERE user_prompt='do it'"
        if run != LESSON:
            yield run, "UPDATE responses.stream_blocks SET content='changed'"
            yield run, "DELETE FROM responses.stream_blocks"


def scope_cases():
    """What each change makes of the lesson example in the rule the trainer and the manifest share."""
    turn = "(SELECT id FROM memory.operator_turns WHERE user_prompt='do it')"

    def opened(by, kind, at_close):
        return (f"UPDATE memory.turn_facts SET prompt_kind='{kind}',prompt_kind_at_close='{at_close}' "
                f"WHERE operator_turn_id={turn}; UPDATE memory.operator_turns SET opened_by='{by}' WHERE id={turn}")

    def used(target):
        return ("INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,session_id,decided_at,"
                "available_at,features,target,writer,source,source_key,revision,origins) SELECT point,variant,'used',"
                f"item_key,group_key,session_id,decided_at,available_at,features,'{target}',writer,source,source_key,"
                "revision,origins FROM decisions.learning_examples WHERE source='lesson_receipt'")

    yield "eligible", "SELECT"
    yield "eligible", opened("launcher", "launcher", "launcher")
    yield "eligible,eligible", used("true")
    yield "eligible,receipt_disputed", used("false")
    yield "prompt_origin", opened("machine", "task-notification", "task-notification")
    yield "prompt_origin", opened("machine", "genuine", "genuine")
    yield "prompt_origin", opened("operator", "peer-message", "peer-message")
    yield "prompt_reclassified", opened("machine", "task-notification", "genuine")
    yield "turn_facts_changed", "UPDATE memory.turn_facts SET reclassified_at=now()"
    yield "prompt_changed", "UPDATE requests.requests SET human_prompt='edited' WHERE human_prompt='do it'"
    yield "turn_left_out", "INSERT INTO eval.population_exclusions(session_id,operator_turn_id,reason," \
        f"import_batch_id) SELECT session_id,id,'scratch_project',1 FROM memory.operator_turns WHERE id={turn}"
    yield "turn_unknown", f"DELETE FROM memory.operator_turns WHERE id={turn}"
    yield "source_withdrawn", "INSERT INTO eval.population_exclusions(session_id,reason,import_batch_id) " \
                              "SELECT id,'scratch_project',1 FROM sessions.sessions"
    yield "source_withdrawn", "UPDATE memory.lessons SET text='edited'"
    yield "session_out_of_scope", "UPDATE sessions.sessions SET kind='subagent'"
    yield "session_family_changed", "UPDATE sessions.sessions SET parent_session_id=" \
        "(SELECT max(id) FROM sessions.sessions) WHERE id=(SELECT min(id) FROM sessions.sessions)"
    yield "lesson_changed", "UPDATE memory.lessons SET revision=revision+1"
    yield "lesson_retired", "UPDATE memory.lessons SET retired_at=now(),retired_kind='outcome',retired_reason='test'"
    yield "lesson_retired", "UPDATE memory.lessons SET expires_at=now()"
    yield "lesson_of_another_project", "INSERT INTO projects.projects(project_path,display_name) VALUES " \
        "('test/other','other'); UPDATE memory.lessons SET project_id=" \
        "(SELECT id FROM projects.projects WHERE display_name='other')"
    yield "supply_changed", "UPDATE memory.supplied_items SET supplied_at='2025-01-03'"
    yield "supply_not_a_choice", "UPDATE memory.supplied_items SET route='standing'"
    yield "supply_not_a_choice", "UPDATE memory.supplied_items SET chosen_by='step'"
    yield "supply_not_a_choice", "UPDATE memory.supplied_items SET chance=0.5"
    yield "receipt_unproven", "DELETE FROM tools.uses"
    yield "receipt_unproven", "DELETE FROM decisions.lesson_receipts"
    yield "receipt_disputed", "INSERT INTO memory.supplied_item_verdicts(supplied_item_id,verdict,rationale,model," \
        "input_text,hand_verdict,hand_checked_at) SELECT id,'used','test','test','test','not_applicable',now() " \
        "FROM memory.supplied_items"


def check_scope():
    """The manifest exports the lesson example exactly while the shared rule allows it."""
    asked = "SELECT string_agg(coalesce(reason,'eligible'),',' ORDER BY id) FROM decisions.lesson_comparison_scope"
    # Every change that revokes the manifest's example has to have a reason here as well.
    cases = [*scope_cases(), *((None, change) for run, change in revocations() if run == LESSON)]
    lines = query(f"\\set run_id {LESSON}\n" + "".join(
        f"BEGIN;\n{change};\n{asked};\n{TEST_BODY}\nROLLBACK;\n\\echo --end--\n" for _, change in cases))
    for expected, change in cases:
        end = lines.index("--end--")
        (reason, header, *examples), lines = lines[:end], lines[end + 1:]
        assert reason == expected or (expected is None and reason != "eligible"), f"{reason} after {change}"
        assert len(examples) == reason.startswith("eligible"), f"The manifest disagrees after {change}"
        assert json.loads(header)["id"] == LESSON
    assert not lines
    print(f"Verified {len(cases)} changes against the shared lesson rule.")


def baseline(run):
    header, *examples = map(json.loads, query(f"\\set run_id {run}\n{SQL}"))
    assert len(cohort.validate(header, examples)) == 1, header["point"]
    assert "what_the_tools_show" not in examples[0]["spans"]
    if run in (REACTION, CORRECTION, CHECK):
        assert examples[0]["spans"]["earlier_request"] == 'déjà / "test"'
        assert examples[0]["spans"]["answer_before_the_request"] == 'before'
    assert cohort.prepare(header, examples, "test", False)[0], header["point"]
    return dict(header, evidence_digest=cohort.digest([header, examples]))


def check_vectors():
    path = ROOT.parents[2] / "crates/mike-base/src/llm/decisions/learning/sql/reader_vectors.sql"
    sql = path.read_text()
    for i, value in enumerate((":tid", ":sid", "'2025-01-06'::timestamptz", ":nrid", ":lid"), 1):
        sql = sql.replace(f"${i}", value)
    found = query(r"""
BEGIN;
SELECT id AS tid, session_id AS sid FROM memory.operator_turns WHERE user_prompt='do it' \gset
SELECT id AS ntid, start_request_id AS nrid FROM memory.operator_turns WHERE user_prompt='thanks' \gset
SELECT id AS lid FROM memory.lessons WHERE text='run checks' \gset
INSERT INTO memory.operator_turn_chunks(turn_id,chunk_idx,chunk_role_id,chunk_text,chunk_embedding,
                                         embedding_model,embedded_at)
SELECT t.id,0,k.id,CASE k.code WHEN 'prompt' THEN t.user_prompt ELSE t.final_assistant_text END,
       array_fill(0.4::real,ARRAY[768])::vector,'embeddinggemma','2025-01-05'
FROM memory.operator_turns t CROSS JOIN memory.chunk_roles k
WHERE t.id IN (:tid,:ntid) AND k.code IN ('prompt','assistant');
UPDATE memory.lessons SET embedding_model='embeddinggemma',embedded_at='2025-01-03',
    embedding=array_fill(0.4::real,ARRAY[768])::vector WHERE id=:lid;
CREATE TEMP VIEW available AS """ + sql + """;
SELECT string_agg(role,',' ORDER BY role) FROM available;
UPDATE memory.operator_turn_chunks SET embedded_at='2025-01-07' WHERE turn_id=:tid AND
    chunk_role_id=(SELECT id FROM memory.chunk_roles WHERE code='assistant');
SELECT string_agg(role,',' ORDER BY role) FROM available;
UPDATE memory.operator_turn_chunks SET embedding_model='different' WHERE turn_id=:ntid;
SELECT string_agg(role,',' ORDER BY role) FROM available;
INSERT INTO eval.population_exclusions(session_id,operator_turn_id,reason,import_batch_id)
    VALUES (:sid,:tid,'scratch_project',1);
SELECT count(*) FROM available;
ROLLBACK;""")
    assert found == ["assistant,lesson,prompt,reply", "lesson,prompt,reply", "lesson,prompt", "0"]


def check_compact():
    setup = r"""
BEGIN;
INSERT INTO decisions.learning_artifacts(point,variant,axis,digest,format,model)
SELECT point,variant,axis,repeat('2',64),1,'{}' FROM decisions.learning_runs WHERE id=:run_id
RETURNING id AS head \gset
UPDATE decisions.learning_runs SET decision='kept', artifact_id=:head,
    metrics='{"context_reader":{"selected":true,"encoder":"embeddinggemma-768-first128-v1"}}'
WHERE id=:run_id;
"""
    rows = query(f"\\set run_id {VERDICT}\n" + setup + TEST_BODY +
                 "UPDATE decisions.learning_texts SET expires_at=now();\n" + TEST_BODY + "ROLLBACK;")
    header, train, revoked = map(json.loads, rows)
    assert header["context_head"]["digest"] == "2" * 64
    assert train["context_inputs"] is None
    assert revoked["context_head"] is None


def by_machine(before="before"):
    """The turn before the request was opened by a machine, and the decision read it as such."""
    text = {"answer_before_the_request": before, "assistant_turn_end": "result", "operator_request": "do it"}
    said = json.dumps(text, ensure_ascii=False, separators=(",", ":"))
    earlier = "(SELECT id FROM memory.operator_turns WHERE user_prompt LIKE 'déjà%')"
    return f"""UPDATE memory.operator_turns SET opened_by='machine' WHERE id={earlier};
UPDATE memory.turn_facts SET prompt_kind='task-notification' WHERE operator_turn_id={earlier};
CREATE TEMP TABLE receipt ON COMMIT DROP AS SELECT * FROM decisions.evidence;
DELETE FROM decisions.evidence;
UPDATE receipt SET detail = detail || jsonb_build_object('dialogue_digest',
    encode(sha256(convert_to('{said}', 'UTF8')), 'hex'));
INSERT INTO decisions.evidence OVERRIDING SYSTEM VALUE SELECT * FROM receipt"""


def check_left_out():
    """An omission is named without its words. Any later change refuses the frozen selection."""
    changes = [change for run, change in revocations() if run == CHECK]
    cases = [("SELECT", by_machine()), ("SELECT", by_machine("other")), *((c, by_machine()) for c in changes)]
    lines = query(f"\\set run_id {CHECK}\n" + "".join(
        f"BEGIN;\n{setup};\n{change};\n{TEST_BODY}\nROLLBACK;\n" for change, setup in cases))
    assert len(lines) == len(cases), "Unverified text was exported"
    frozen, stale, *changed = map(json.loads, lines)
    [row] = frozen["left_out"]
    assert row["reasons"] == ["previous_turn_by_machine"] and row["proof_valid"] is True
    assert set(row) == {"id", "group_key", "family", "item_key", "decided_at", "known_at", "role", "writer",
                        "source", "version", "revision", "proof_valid", "reasons"}
    for words in ("do it", "result", "before", "déjà", "task-notification"):
        assert words not in json.dumps(row, ensure_ascii=False), words
    assert verified.check(frozen, []) == []
    original = verified.selection(frozen, [])
    for header, (change, _) in zip([stale, *changed], [("another dialogue", None), *cases[2:]], strict=True):
        try:
            cohort.validate(header, [])
            raise AssertionError(f"The direct comparison accepted a run without its text after {change}")
        except cohort.Unavailable:
            pass
        try:
            assert verified.selection(header, []) != original, f"Kept the frozen selection after {change}"
        except cohort.Unavailable:
            pass
    assert stale["left_out"][0]["reasons"] == ["dialogue_changed", "previous_turn_by_machine"]
    print(f"Verified the reason for an omission and {len(changes)} later changes to it.")


def check():
    check_vectors()
    check_compact()
    check_scope()
    check_left_out()
    docs = {run: baseline(run) for run in RUNS}
    cases = list(revocations())
    # Each change is visible only inside its own rollback. Batch the calls to psql.
    batch = "".join(f"\\set run_id {run}\nBEGIN;\n{change};\n{TEST_BODY}\nROLLBACK;\n\\echo --end--\n"
                    for run, change in cases)
    lines = iter(query(batch))
    for run, change in cases:
        header = json.loads(next(lines))
        assert header["id"] == run and next(lines) == "--end--", f"Private row exported after {change}"
        for attempt in (lambda header=header: cohort.validate(header, []),
                        lambda run=run: artifacts.verify_evidence(docs[run])):
            with patch.object(cohort, "read_run", return_value=(header, [])):
                try:
                    attempt()
                except cohort.Unavailable:
                    continue
                raise AssertionError(f"Accepted a revoked example after {change}")
    assert next(lines, None) is None
    print(f"Verified {len(docs)} valid runs and {len(cases)} revocations before export and reuse.")


def template_database():
    # Concurrent branches have separate test templates. Ignore older schemas.
    names = query("""SELECT datname FROM pg_database WHERE datistemplate AND datallowconn
         AND datname ~ '^claude_proxy_test_template_[a-f0-9]+$' ORDER BY oid DESC""", "postgres")
    probe = """SELECT to_regclass('decisions.judged_turns_v') IS NOT NULL
                  AND to_regclass('decisions.learning_texts') IS NOT NULL
                  AND to_regclass('decisions.lesson_comparison_scope') IS NOT NULL
                  AND to_regprocedure('decisions.blind_state(bigint)') IS NOT NULL
                  AND to_regprocedure('decisions.withdraw_texts()') IS NOT NULL"""
    for name in names:
        if query(probe, name) == ["t"]:
            return name
    raise SystemExit("Prepare the current Mike test schema in mike-test-pg first")


def main():
    if not __debug__:
        raise SystemExit("Run without -O to enable assertions")
    template = template_database()
    subprocess.run(["docker", "exec", CONTAINER, "createdb", "-U", "postgres", "-T", template, DB], check=True)
    try:
        query((ROOT / "test_sources.sql").read_text())
        check()
    finally:
        subprocess.run(["docker", "exec", CONTAINER, "dropdb", "-U", "postgres", DB], check=True)


if __name__ == "__main__":
    main()
