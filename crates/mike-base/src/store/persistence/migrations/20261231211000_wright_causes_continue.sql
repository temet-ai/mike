-- mike#781: a change of a machine, link, dependency, role or setting, or a failed request, wakes the
-- Wright checks that depend on it, for the machine or role that changed where the check can be
-- narrowed. An investigation continues its cause: findings name the one before them, ask and answer
-- questions, and keep what they ruled out. A reply and a known fix taken over by another machine
-- carry a fence, so the runner that lost them cannot write.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION mike.notify_row_changed_request_errors() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('proxy.row_changed', json_build_object(
        'table',      'request_errors',
        'id',         NEW.id::text,
        'session_id', NULL,
        'op',         TG_OP
    )::text);
    RETURN NULL;
END; $$;

CREATE TRIGGER trg_request_errors_row_changed
AFTER INSERT ON requests.errors
FOR EACH ROW WHEN (NEW.message <> 'client cancelled')
EXECUTE FUNCTION mike.notify_row_changed_request_errors();

ALTER TABLE wright.problems ADD COLUMN subject text;
COMMENT ON COLUMN wright.problems.subject IS
    'The machine or role a narrowed check found this problem for, from the evidence. A run for one subject closes only problems of that subject.';

ALTER TABLE wright.check_runs
    ADD COLUMN subject text,
    ADD COLUMN woken_by text[],
    ADD COLUMN woken_at timestamptz;
COMMENT ON COLUMN wright.check_runs.subject IS
    'The one machine or role this run looked at. Null for a run of the whole check.';
COMMENT ON COLUMN wright.check_runs.woken_by IS
    'The changes that caused this run, such as link or role. Null for a run on the schedule.';
COMMENT ON COLUMN wright.check_runs.woken_at IS
    'When the first of those changes was seen.';

UPDATE wright.checks
   SET params = params || '{"wakes": ["request_error"]}', updated_at = now()
 WHERE name = 'request_failures';

UPDATE wright.checks
   SET params = params || '{"wakes": ["link", "dependency"]}', updated_at = now()
 WHERE name = 'llm_role_errors';

UPDATE wright.checks
   SET cadence = 'event',
       params = params || '{"wakes": ["role", "machine"], "subject": "role"}',
       query = $q$SELECT 'lease'::text AS scope,
       r.role::text AS resource,
       jsonb_build_object(
           'subject', r.role,
           'holder', m.name,
           'holder_machine', r.holder_machine,
           'status', r.status,
           'heartbeat_age_secs', r.heartbeat_age_secs,
           'last_skip', r.last_skip) AS evidence
  FROM (SELECT w.role, w.holder_machine, w.status, w.heartbeat_age_secs, w.last_skip
          FROM state.worker_roles w
         WHERE $1->'subjects' IS NULL OR $1->'subjects' ? w.role) r
  LEFT JOIN projects.machines m ON m.machine_uuid = r.holder_machine
 WHERE r.status IN ('holder_down', 'stopped', 'held_by_nobody', 'lease_expired', 'not_admitted')
 ORDER BY r.role
 LIMIT 200$q$,
       updated_at = now()
 WHERE name = 'lease_without_live_holder';

UPDATE wright.checks
   SET expects = 'Every setting in force that names a model or provider can be run by each up machine that holds a role needing it.',
       params = params || '{"wakes": ["role", "link", "machine", "settings"], "subject": "machine"}',
       query = $q$WITH caps AS (
    SELECT n.machine_uuid, n.name, n.roles, substr(c.key, 9) AS setting,
           (c.value->>'ok')::boolean AS ok, c.value->>'detail' AS detail
      FROM state.machine_now n
     CROSS JOIN LATERAL jsonb_each(n.capabilities) AS c(key, value)
     WHERE ($1->'subjects' IS NULL OR $1->'subjects' ? n.machine_uuid::text)
       AND n.up AND c.key LIKE 'setting:%'
)
SELECT 'setting'::text AS scope,
       (setting || ' on ' || name)::text AS resource,
       jsonb_build_object(
           'subject', machine_uuid,
           'machine_uuid', machine_uuid,
           'setting', setting,
           'machine', name,
           'detail', detail) AS evidence
  FROM caps
 WHERE NOT ok
   AND roles && string_to_array(split_part(coalesce(detail, ''), ' | roles: ', 2), ',')
 ORDER BY setting, name
 LIMIT 200$q$,
       updated_at = now()
 WHERE name = 'setting_machine_cannot_run';

INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params, impact)
SELECT 'setting_no_machine_can_run', c.source, 'regular',
       'Every setting in force that names a model or provider can be run by at least one up machine.',
       'sql',
       $q$SELECT 'setting'::text AS scope,
       (substr(c.key, 9) || ' on no machine')::text AS resource,
       jsonb_build_object('setting', substr(c.key, 9), 'machines_reporting', count(*)) AS evidence
  FROM state.machine_now n
 CROSS JOIN LATERAL jsonb_each(n.capabilities) AS c(key, value)
 WHERE n.up AND c.key LIKE 'setting:%'
 GROUP BY c.key
HAVING NOT bool_or((c.value->>'ok')::boolean)
 ORDER BY c.key
 LIMIT 200$q$,
       '{"wakes": ["role", "link", "machine", "settings"]}', c.impact
  FROM wright.checks c
 WHERE c.name = 'setting_machine_cannot_run'
ON CONFLICT (name) DO NOTHING;

ALTER TABLE wright.findings
    ADD COLUMN continues bigint REFERENCES wright.findings(id) ON DELETE SET NULL,
    ADD COLUMN cause_id bigint REFERENCES wright.causes(id) ON DELETE SET NULL,
    ADD COLUMN ruled_out jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(ruled_out) = 'array'),
    ADD COLUMN compared_at timestamptz;
UPDATE wright.findings SET compared_at = created_at;
CREATE INDEX idx_wright_findings_continues ON wright.findings (continues) WHERE continues IS NOT NULL;
CREATE INDEX idx_wright_findings_cause ON wright.findings (cause_id) WHERE cause_id IS NOT NULL;
CREATE INDEX idx_wright_findings_uncompared ON wright.findings (id DESC) WHERE compared_at IS NULL;
COMMENT ON COLUMN wright.findings.continues IS
    'The newest accepted finding of the cause when this one was accepted.';
COMMENT ON COLUMN wright.findings.cause_id IS
    'The cause when the finding was accepted. The cause it belongs to now is that of its problem, so a merge or a separation moves it.';
COMMENT ON COLUMN wright.findings.compared_at IS
    'When this finding was compared with the other causes and follow-ups. Null while that is still to do.';

ALTER TABLE wright.investigations
    ADD COLUMN boot_id bigint,
    ADD COLUMN input_bytes bigint,
    ADD COLUMN refused_output text,
    ADD COLUMN cost_usd double precision CHECK (cost_usd >= 0),
    ADD COLUMN resumed_from bigint REFERENCES wright.findings(id) ON DELETE SET NULL,
    ADD COLUMN compares bigint REFERENCES wright.findings(id) ON DELETE SET NULL,
    DROP CONSTRAINT investigations_mode_check,
    ADD CONSTRAINT investigations_mode_check CHECK (mode IN ('investigate', 'repair', 'answer', 'compare'));
CREATE INDEX idx_wright_investigations_resumed ON wright.investigations (resumed_from) WHERE resumed_from IS NOT NULL;
CREATE INDEX idx_wright_investigations_compares ON wright.investigations (compares) WHERE compares IS NOT NULL;
COMMENT ON COLUMN wright.investigations.refused_output IS
    'What a live run wrote that mike did not accept, for the next attempt to correct. Never set for a run that was killed, reconciled or had lost its row.';
COMMENT ON COLUMN wright.investigations.cost_usd IS
    'Claude Code''s estimate at list price for this run alone. Null when it gave none.';
COMMENT ON COLUMN wright.investigations.resumed_from IS
    'The accepted finding whose Claude conversation this run continued.';
COMMENT ON COLUMN wright.investigations.compares IS
    'The accepted finding a comparing run compares with the other causes.';

CREATE TABLE wright.open_questions (
    id          bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    problem_id  bigint      NOT NULL REFERENCES wright.problems(id) ON DELETE CASCADE,
    finding_id  bigint      NOT NULL REFERENCES wright.findings(id) ON DELETE CASCADE,
    question    text        NOT NULL CHECK (btrim(question) <> '' AND char_length(question) <= 400),
    answer      text        CHECK (btrim(answer) <> ''),
    answered_by bigint      REFERENCES wright.findings(id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX idx_wright_open_questions_problem ON wright.open_questions (problem_id, id);
CREATE INDEX idx_wright_open_questions_finding ON wright.open_questions (finding_id);
CREATE INDEX idx_wright_open_questions_answered_by ON wright.open_questions (answered_by) WHERE answered_by IS NOT NULL;
COMMENT ON TABLE wright.open_questions IS
    'mike#781: what an accepted finding left open. A question stays open until a finding of the same cause answers it.';

ALTER TABLE wright.followup_findings ADD COLUMN title text, ADD COLUMN body text;
COMMENT ON COLUMN wright.followup_findings.title IS
    'The words of the finding that is linked. The follow-up itself keeps the words of the finding that opened it, which can belong to another cause.';

CREATE TABLE wright.provider_threads (
    finding_id      bigint      PRIMARY KEY REFERENCES wright.findings(id) ON DELETE CASCADE,
    purpose         text        NOT NULL CHECK (purpose IN ('investigate', 'root_cause')),
    machine_uuid    uuid        NOT NULL,
    session_uuid    uuid        NOT NULL,
    program         text        NOT NULL,
    model           text        NOT NULL,
    context_tokens  bigint      NOT NULL CHECK (context_tokens >= 0),
    total_usd       double precision,
    sha256          text        NOT NULL,
    last_request_at timestamptz NOT NULL,
    dropped_at      timestamptz,
    drop_reason     text,
    CHECK ((dropped_at IS NULL) = (drop_reason IS NULL))
);
CREATE INDEX idx_wright_provider_threads_kept ON wright.provider_threads (machine_uuid, last_request_at) WHERE dropped_at IS NULL;
COMMENT ON TABLE wright.provider_threads IS
    'mike#781: the Claude conversation of an accepted finding, kept as a file on one machine. The next investigation of the cause forks from it while it is under 55 minutes old.';

ALTER TABLE wright.reply_jobs
    ADD COLUMN fence bigint NOT NULL DEFAULT 0,
    ADD COLUMN claim_machine_uuid uuid,
    ADD COLUMN claim_boot_id bigint;
COMMENT ON COLUMN wright.reply_jobs.fence IS
    'Goes up with every claim. A write that names an older one changes nothing.';

ALTER TABLE wright.actions ADD COLUMN fence bigint NOT NULL DEFAULT 1;
COMMENT ON COLUMN wright.actions.fence IS
    'Goes up each time another pass takes the action over. A write that names an older one changes nothing.';

DROP INDEX IF EXISTS wright.wright_inbox_unread;
CREATE INDEX idx_wright_inbox_problem ON wright.inbox (problem_id, id) WHERE problem_id IS NOT NULL;
CREATE INDEX idx_wright_inbox_followup ON wright.inbox (ref_id, id) WHERE kind = 'followup';

-- retry_at is new: a cause whose investigation failed waits 30 minutes, doubling, so others go first.
CREATE OR REPLACE VIEW wright.cause_queue AS
WITH open_eps AS (
    SELECT p.id AS problem_id, p.cause_id, p.check_name, p.resource, p.opened_at,
           e.id AS episode_id, e.observations, k.impact, a.amount
      FROM wright.problems p
      JOIN wright.episodes e ON e.problem_id = p.id AND e.closed_at IS NULL
      JOIN wright.checks k ON k.name = p.check_name
     CROSS JOIN LATERAL (
         SELECT COALESCE(max((v.value #>> '{}')::float8), 0) AS amount
           FROM jsonb_each(CASE WHEN jsonb_typeof(e.evidence) = 'object'
                                THEN e.evidence ELSE '{}'::jsonb END) v
          WHERE v.key IN ('left_undone', 'lessons', 'failed')
            AND jsonb_typeof(v.value) = 'number'
            AND (v.value #>> '{}')::float8 > 0
     ) a
     WHERE p.state = 'open'
       AND p.cause_id IS NOT NULL
),
answered AS (
    SELECT f.id, f.problem_id, f.episode_id
      FROM wright.findings f
     WHERE NOT EXISTS (
         SELECT 1 FROM wright.repairs r
          WHERE r.finding_id = f.id AND r.state = 'ineffective')
),
found AS (
    SELECT o.cause_id, max(f.id) AS finding_id
      FROM open_eps o
      JOIN answered f ON f.episode_id = o.episode_id
     GROUP BY o.cause_id
),
followed AS (
    SELECT o.cause_id, max(fu.id) AS followup_id, max(fu.issue_number) AS issue_number
      FROM open_eps o
      JOIN answered f ON f.problem_id = o.problem_id
      JOIN wright.followup_findings ff ON ff.finding_id = f.id
      JOIN wright.followups fu ON fu.id = ff.followup_id
     WHERE fu.state IN ('open', 'filed', 'handed_off', 'batched', 'stuck')
     GROUP BY o.cause_id
),
tried AS (
    SELECT o.cause_id,
           count(*) FILTER (WHERE i.state <> 'unavailable') AS attempts,
           max(i.created_at) AS last_attempt_at,
           max(i.ended_at) FILTER (WHERE i.mode = 'investigate'
                                     AND i.state IN ('failed', 'killed', 'reconciled')) AS failed_at,
           count(*) FILTER (WHERE i.mode = 'investigate'
                              AND i.state IN ('failed', 'killed', 'reconciled')) AS failures
      FROM open_eps o
      JOIN wright.investigations i ON i.episode_id = o.episode_id
     GROUP BY o.cause_id
),
grouped AS (
    SELECT o.cause_id,
           count(*) AS problems,
           sum(o.observations) AS observations,
           min(o.opened_at) AS opened_at,
           max(o.impact) AS impact,
           sum(o.amount) AS amount,
           (array_agg(o.problem_id ORDER BY o.observations DESC, o.problem_id))[1] AS problem_id,
           (array_agg(o.episode_id ORDER BY o.observations DESC, o.problem_id))[1] AS episode_id,
           (array_agg(o.check_name ORDER BY o.observations DESC, o.problem_id))[1] AS check_name,
           (array_agg(o.resource ORDER BY o.observations DESC, o.problem_id))[1] AS resource
      FROM open_eps o
     GROUP BY o.cause_id
)
SELECT g.cause_id, g.problem_id, g.episode_id, g.check_name, g.resource,
       g.problems, g.observations, g.opened_at,
       COALESCE(t.attempts, 0) AS attempts, t.last_attempt_at,
       fd.finding_id, fw.followup_id, fw.issue_number,
       wright.has_enabled_remedy(g.check_name) AS remedied,
       s.priority,
       (c.pinned_at IS NOT NULL) AS pinned,
       c.operator_priority,
       COALESCE(c.operator_priority, s.priority) AS rank_priority,
       c.group_id,
       rp.statement,
       g.impact,
       g.amount,
       t.failed_at + interval '30 minutes' * power(2, LEAST(t.failures, 10) - 1) AS retry_at
  FROM grouped g
  JOIN wright.causes c ON c.id = g.cause_id
  CROSS JOIN LATERAL (
      SELECT round((g.problems + ln(1 + g.observations)
                    + extract(epoch FROM now() - g.opened_at) / 86400.0
                    + g.impact + ln(1 + g.amount))::numeric, 2)::float8 AS priority
  ) s
  LEFT JOIN tried t USING (cause_id)
  LEFT JOIN found fd USING (cause_id)
  LEFT JOIN followed fw USING (cause_id)
  JOIN wright.problems rp ON rp.id = g.problem_id;
