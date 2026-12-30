pub const ELIGIBLE_BASE: &str = "FROM memory.operator_turns t
   JOIN memory.turn_facts f ON f.operator_turn_id = t.id
   JOIN sessions.sessions ks ON ks.id = f.session_id
   JOIN sessions.session_lifecycle kl ON kl.session_id = ks.id
   JOIN requests.requests r ON r.id = t.start_request_id
  WHERE t.closed_at IS NOT NULL
    AND f.prompt_kind IN ('genuine', 'launcher')
    AND ks.kind IN ('interactive', 'stage', 'unknown')
    AND kl.last_active_at > now() - interval '24 hours'
    AND r.claude_code_agent_id IS NULL
    AND (f.next_state = 'resolved'
         OR (f.next_state = 'none_session_settled'
             AND (kl.lifecycle = 'ended' OR kl.last_active_at <= now() - interval '20 hours')))";

pub const NOT_LEFT_OUT: &str = "AND NOT EXISTS (
        SELECT 1 FROM eval.population_exclusions x
         WHERE x.session_id = t.session_id AND x.withdrawn_at IS NULL
           AND (x.operator_turn_id IS NULL
                OR x.operator_turn_id IN (t.id, f.next_genuine_turn_id)))";

pub const HISTORY_BASE: &str = "FROM memory.operator_turns t
   JOIN memory.turn_facts f ON f.operator_turn_id = t.id
   JOIN sessions.sessions ks ON ks.id = f.session_id
   JOIN requests.requests r ON r.id = t.start_request_id
  WHERE t.closed_at IS NOT NULL
    AND ks.kind IN ('interactive', 'stage', 'unknown')
    AND r.claude_code_agent_id IS NULL
    AND f.next_state IN ('resolved', 'none_session_settled')";

pub const FROM_A_PERSON: &str = "AND f.prompt_kind = 'genuine'";

pub const FROM_A_PERSON_OR_TO_A_STAGE: &str = "AND (f.prompt_kind = 'genuine'
         OR (f.prompt_kind = 'launcher' AND ks.kind = 'stage'))";

pub const MAY_HAVE_SOMETHING_TO_JUDGE: &str =
    "AND (f.next_state = 'resolved' OR COALESCE(t.final_assistant_text, '') <> '')";

pub const QUEUED: &str = "AND t.judge_queued_at IS NOT NULL";

pub const NOTHING_TO_JUDGE: &str = "nothing_to_judge";

pub const NOT_PERMANENT: &str = "AND t.judge_failure_reason IS DISTINCT FROM 'permanent'
    AND NOT (t.judge_failure_reason IS NOT DISTINCT FROM 'nothing_to_judge'
             AND f.next_state = 'none_session_settled')";

pub const NO_LIVE_VERDICT: &str = "AND NOT EXISTS (
        SELECT 1 FROM memory.turn_verdicts v
         WHERE v.operator_turn_id = t.id AND v.mode = 'live'
           AND v.bundle_id = $1 AND v.reaction IS NOT NULL
           AND v.next_genuine_request_id IS NOT DISTINCT FROM f.next_genuine_request_id)";

pub const BACKOFF_ELAPSED: &str =
    "AND (t.judge_next_attempt_at IS NULL OR t.judge_next_attempt_at <= now())";

pub const LEASE_FREE: &str =
    "AND (t.judge_claimed_until IS NULL OR t.judge_claimed_until <= now())";

pub fn eligible_without_verdict() -> String {
    format!("{ELIGIBLE_BASE} {NOT_LEFT_OUT} {NOT_PERMANENT} {NO_LIVE_VERDICT}")
}

pub fn history_without_verdict() -> String {
    format!("{HISTORY_BASE} {FROM_A_PERSON} {NOT_LEFT_OUT} {NOT_PERMANENT} {NO_LIVE_VERDICT}")
}

pub fn missed_without_verdict() -> String {
    format!(
        "{HISTORY_BASE} {FROM_A_PERSON_OR_TO_A_STAGE} {MAY_HAVE_SOMETHING_TO_JUDGE} \
         {NOT_LEFT_OUT} {NOT_PERMANENT} {NO_LIVE_VERDICT}"
    )
}

pub fn queued_without_verdict() -> String {
    format!("{ELIGIBLE_BASE} {QUEUED} {NOT_LEFT_OUT} {NOT_PERMANENT} {NO_LIVE_VERDICT}")
}

#[cfg(test)]
#[path = "eligibility_db_tests.rs"]
mod db_tests;
