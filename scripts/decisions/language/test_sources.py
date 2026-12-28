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
LESSON, REACTION, CHECK, VERDICT, CORRECTION, DIRECT, READING, NOTE = RUNS = range(1, 9)
OPEN = (DIRECT, READING, NOTE)


def query(sql, database=DB):
    settings = "PGOPTIONS=-c statement_timeout=5000 -c lock_timeout=2000"
    run = subprocess.run([
        "docker", "exec", "-i", "-e", settings, CONTAINER, "psql", "-XqAt", "-U", "postgres",
        "-v", "ON_ERROR_STOP=1", "-d", database,
    ], input=sql, text=True, stdout=subprocess.PIPE, check=True, timeout=40)
    return run.stdout.splitlines()


def observed(source, state, value="true", tool_uses=None):
    """A later look at the shipment, as decisions.observe would append it."""
    answer = f"'{value}'" if state == "settled" else "NULL"
    detail = "detail" if tool_uses is None else f"detail || '{{\"tool_uses\":{tool_uses}}}'"
    return ("INSERT INTO decisions.evidence(point,axis,item_key,state,value,writer,source,source_version,source_key,"
            f"partial,observed_at,available_at,stated_at,detail,observation,supersedes_id) SELECT point,axis,item_key,"
            f"'{state}',{answer},writer,source,source_version,source_key,partial,observed_at,now(),stated_at,{detail},2,id "
            f"FROM decisions.evidence WHERE axis='shipment_happened' AND source='{source}'")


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
    for run in OPEN:
        yield run, "DELETE FROM tools.uses"
        yield run, "DELETE FROM decisions.evidence WHERE source='turn_receipts_v1'"
        yield run, "UPDATE memory.operator_turns SET final_assistant_text=''"
        yield run, "UPDATE decisions.opportunities SET first_asked_at='2025-01-06' " \
                   "WHERE variant='turn_judge_stop_v1'" if run != READING else observed("turn_outcomes_read_v1", "unknown")
        yield run, observed("turn_receipts_v1", "settled")
    yield READING, observed("turn_outcomes_v1", "unknown")
    for run, source in ((DIRECT, "turn_outcomes_v1"), (READING, "turn_outcomes_read_v1")):
        yield run, "DELETE FROM tools.results"
        yield run, f"DELETE FROM decisions.evidence WHERE source='{source}'"
        yield run, observed(source, "unknown")
        yield run, observed(source, "settled", "false")
        yield run, observed(source, "settled", tool_uses="[]")
        yield run, observed(source, "settled", tool_uses="[0]")
    yield NOTE, "UPDATE workspace.session_notes SET body='edited'"
    yield NOTE, "UPDATE workspace.session_notes SET status='withdrawn'"
    yield NOTE, "DELETE FROM workspace.session_notes"
    yield NOTE, "UPDATE decisions.items SET left_out_by='test' WHERE axis='shipment_happened'"
    yield NOTE, "UPDATE decisions.opportunities SET mode='shadow' WHERE variant='turn_judge_stop_v1'"
    yield VERDICT, "UPDATE decisions.learning_texts SET expires_at=now()"
    yield CORRECTION, """UPDATE decisions.snapshots SET state=state || '{"stage":"other"}'"""
    for run in (REACTION, CORRECTION, CHECK, *OPEN):
        yield run, "DELETE FROM memory.operator_turns WHERE user_prompt LIKE 'déjà%'"
        yield run, "DELETE FROM responses.stream_blocks WHERE content='before'"
        yield run, "INSERT INTO eval.population_exclusions(session_id,operator_turn_id,reason,import_batch_id) " \
                   "SELECT session_id,id,'scratch_project',1 FROM memory.operator_turns WHERE user_prompt LIKE 'déjà%'"
    for run in (CHECK, *OPEN):
        yield run, "UPDATE memory.operator_turns SET user_prompt='changed' WHERE user_prompt='do it'; " \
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

    delayed = f"UPDATE memory.operator_turns SET created_at='2025-01-02 01:00 UTC' WHERE id={turn}; "
    yield "eligible", "SELECT"
    yield "eligible", delayed
    yield "turn_unknown", delayed + (
        "UPDATE requests.requests SET created_at='2025-01-02 00:01 UTC' WHERE human_prompt='do it'")
    yield "turn_unknown", delayed + "UPDATE requests.requests SET human_prompt='edited' WHERE human_prompt='do it'"
    yield "turn_unknown", delayed + (
        f"WITH other AS (UPDATE requests.requests SET operator_turn_id={turn}, human_prompt='do it' "
        "WHERE human_prompt LIKE 'déjà%' RETURNING id) "
        "UPDATE memory.supplied_items SET request_id=other.id FROM other")
    yield "turn_unknown", (f"UPDATE memory.operator_turns SET created_at=now()+interval '1 hour', "
                           f"closed_at=now()+interval '2 hours' WHERE id={turn}")
    yield "prompt_origin", delayed + opened("machine", "task-notification", "task-notification")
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
    if run in (REACTION, CORRECTION, CHECK, *OPEN):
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


def check_left_out(run):
    """An omission is named without its words. Any later change refuses the frozen selection."""
    changes = [change for changed, change in revocations() if changed == run]
    cases = [("SELECT", by_machine()), ("SELECT", by_machine("other")), *((c, by_machine()) for c in changes)]
    lines = query(f"\\set run_id {run}\n" + "".join(
        f"BEGIN;\n{setup};\n{change};\n{TEST_BODY}\nROLLBACK;\n" for change, setup in cases))
    assert len(lines) == len(cases), "Unverified text was exported"
    frozen, stale, *changed = map(json.loads, lines)
    [row] = frozen["left_out"]
    assert row["reasons"] == ["previous_turn_by_machine"] and row["proof_valid"] is True, row
    assert set(row) == {"id", "group_key", "family", "item_key", "decided_at", "known_at", "role", "writer",
                        "source", "version", "revision", "proof_valid", "reasons"}
    assert frozen["refused"] == []
    for words in ("do it", "result", "before", "déjà", "task-notification", "private note title"):
        assert words not in json.dumps([row, *(h["refused"] for h in changed)], ensure_ascii=False), words
    assert verified.check(frozen, []) == []
    original = verified.selection(frozen, [])
    for header, (change, _) in zip([stale, *changed], [("another dialogue", None), *cases[2:]], strict=True):
        assert len(header["left_out"]) + sum(r["examples"] for r in header["refused"]) == 1, f"Lost after {change}"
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


def check_reasons():
    """What the header says of an example that no longer counts."""
    cases = [
        (DIRECT, observed("turn_outcomes_v1", "unknown"), "label_reopened"),
        (READING, observed("turn_outcomes_v1", "unknown"), "label_reopened"),
        (DIRECT, "UPDATE requests.requests SET claude_code_agent_id='a' WHERE human_prompt='do it'", "origin_changed"),
        (NOTE, "UPDATE workspace.session_notes SET body='edited'", "origin_changed"),
        (DIRECT, "UPDATE decisions.learning_sources SET role='review' WHERE source='turn_outcomes_v1'",
         "withdrawn_or_revised"),
        (DIRECT, "INSERT INTO decisions.learning_reserved_groups(group_key,reason) SELECT group_key,'test' "
                 "FROM decisions.learning_examples LIMIT 1", "reserved"),
        (DIRECT, "INSERT INTO decisions.learning_reserved_groups(group_key,reason) SELECT 'item:' || item_key,'test' "
                 "FROM decisions.learning_examples WHERE source='turn_outcomes_v1'", "reserved"),
        (DIRECT, "INSERT INTO decisions.learning_reserved_groups(group_key,reason) "
                 "SELECT decisions.learning_group(session_id),'test' FROM decisions.learning_examples "
                 "WHERE source='turn_outcomes_v1'", "reserved"),
        # A later version for another source can agree with this one and still invalidate the run.
        (DIRECT, "INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,session_id,decided_at,"
                 "available_at,features,target,writer,source,source_key,revision,ask_digest,origins,created_at) "
                 "SELECT point,variant,axis,item_key,group_key,session_id,decided_at,available_at,features,target,"
                 "writer,source,source_key,2,ask_digest,origins,now() FROM decisions.learning_examples "
                 "WHERE source='turn_outcomes_read_v1'", "disputed"),
        (DIRECT, "INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,session_id,decided_at,"
                 "available_at,features,target,writer,source,source_key,revision,ask_digest,origins) SELECT point,variant,"
                 "axis,item_key,group_key,session_id,decided_at,available_at,features,'false',writer,source,source_key,2,"
                 "ask_digest,origins FROM decisions.learning_examples WHERE source='turn_outcomes_read_v1'", "disputed"),
    ]
    lines = query("".join(f"\\set run_id {run}\nBEGIN;\n{change};\n{TEST_BODY}\nROLLBACK;\n" for run, change, _ in cases))
    assert len(lines) == len(cases)
    for line, (_, change, reason) in zip(lines, cases, strict=True):
        header = json.loads(line)
        said = [r for row in header["left_out"] for r in row["reasons"]] + [r["reason"] for r in header["refused"]]
        assert reason in said, f"{said} after {change}"
    print(f"Verified {len(cases)} reasons for an example that no longer counts.")


def check_challenger_cohort():
    """Replay two agreeing sources in reverse ID order, then invalidate the saved comparison."""
    sql = (ROOT.parent / "challengers/cohort.sql").read_text()
    body = sql[sql.index("SET LOCAL timezone"):]
    revise = """
        INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,session_id,decided_at,
            available_at,features,target,writer,source,source_key,revision,ask_digest,origins)
        SELECT point,variant,axis,item_key,'work:one',session_id,decided_at,available_at,'{"x":1}',
            CASE WHEN source='session_observation_v1' THEN 'false' ELSE target END,
            writer,source,source_key,2,ask_digest,origins
        FROM decisions.learning_examples WHERE axis='shipment_happened' AND revision=1 AND """
    setup = revise + """source IN ('turn_outcomes_v1','turn_outcomes_read_v1') ORDER BY id;
        -- A reserved example without a session contributes a NULL family, which must not block other items.
        UPDATE decisions.learning_sources SET role='test_only'
        WHERE point='turn_judge' AND axis='shipment_happened' AND source='turn_receipts_v1';
        INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,decided_at,available_at,
            features,target,writer,source,source_key,revision)
        SELECT point,variant,axis,'unrelated','other',now(),now(),'{}','true','code','turn_receipts_v1','other',1
        FROM decisions.learning_runs WHERE id=:run_id;
        WITH artifact AS (
            INSERT INTO decisions.learning_artifacts(point,variant,axis,digest,format,model)
            SELECT point,variant,axis,repeat('a',64),1,'{"kind":"yes_no"}'
            FROM decisions.learning_runs WHERE id=:run_id RETURNING id
        )
        UPDATE decisions.learning_runs SET artifact_id=artifact.id, decision='kept', finished_at=now(),
            train_ids=(SELECT array_agg(id ORDER BY id DESC) FROM decisions.learning_examples
                       WHERE axis='shipment_happened' AND revision=2),
            metrics='{"learner_version":2,"learning_curve":[{"percent":100,"measured":true,"cases":2,"test_cases":0}]}'
        FROM artifact WHERE learning_runs.id=:run_id;"""
    reserve = """INSERT INTO decisions.learning_reserved_groups(group_key,reason)
        SELECT {key},'test' FROM decisions.learning_examples WHERE source='turn_outcomes_v1' AND revision=2"""
    changes = [
        "UPDATE decisions.learning_runs SET train_ids=ARRAY[train_ids[1],train_ids[1]] WHERE id=:run_id",
        *(reserve.format(key=k) for k in ("group_key", "decisions.learning_group(session_id)", "'item:' || item_key")),
        revise + "source='session_observation_v1'",
        observed("turn_outcomes_read_v1", "unknown"),
    ]
    lines = iter(query(f"\\set run_id {DIRECT}\n" + "".join(
        f"BEGIN;\n{setup}\n{change};\n{body}\n" for change in ["SELECT", *changes])))
    header, first, last = (json.loads(next(lines)) for _ in range(3))
    assert header["error"] is None and first["id"] > last["id"], header
    assert first["family"] == last["family"] and first["family"] not in (None, first["group_key"])
    for index, change in enumerate(changes):
        refused = json.loads(next(lines))
        reason = "Duplicate examples" if index == 0 else "Evidence no longer eligible"
        assert refused["model"] is None and refused["error"].startswith(reason), change
    assert next(lines, None) is None
    print(f"Verified saved example order and {len(changes)} refusals in challenger replay.")


def check():
    check_challenger_cohort()
    check_vectors()
    check_compact()
    check_scope()
    for run in (CHECK, *OPEN):
        check_left_out(run)
    check_reasons()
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
                  AND EXISTS (SELECT FROM _sqlx_migrations WHERE version=20270101020241 AND success)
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
