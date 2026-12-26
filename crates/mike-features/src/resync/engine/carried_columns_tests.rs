use std::collections::BTreeMap;

use super::all_tables;
use crate::store::persistence::test_support::TestDb;

const LEFT_BEHIND: &[(&str, &str)] = &[
    ("agents.agents", "location_uuid"),
    (
        "memory.lessons",
        "audience audience_role machine_uuid placed_at placement_covered_by placement_id \
         placement_reason portable_origin retired_at retired_by_lesson_id retired_kind \
         retired_reason revision",
    ),
    (
        "memory.operator_turns",
        "delivery evidence_quality judge_attempt_count judge_claimed_until judge_failure_reason \
         judge_model judge_next_attempt_at judge_queued_at judge_rubric_version live_verdict_id \
         outcome_bundle_id outcome_projected_at outcome_projection_version outcome_source \
         rationale reaction unmet_ask",
    ),
    (
        "projects.projects",
        "custom_name merged_at merged_into_id project_uuid",
    ),
    (
        "requests.deltas",
        "sent_patch_bytes sent_patch_end sent_patch_start",
    ),
    (
        "requests.requests",
        "request_number sent_patch_bytes sent_patch_end sent_patch_start",
    ),
    (
        "rules.rules",
        "deleted_at inject_text project_id sort_order style_override title trigger_token",
    ),
    (
        "sessions.sessions",
        "location_uuid machine_uuid overview_tsv placement_revision",
    ),
];

const CAPTURE_TABLES_LEFT_BEHIND: &[&str] = &[
    "requests.delta_correction_state",
    "requests.injected_blocks",
    "requests.response_intercepts",
    "requests.sessionless_requests",
    "sessions.session_analyzer_overrides",
    "sessions.session_goals",
];

const FIXED_VOCABULARIES: &[&str] = &[
    "messages.roles",
    "requests.author_kinds",
    "requests.delta_change_kinds",
    "requests.delta_removed_reasons",
    "requests.methods",
    "requests.predecessor_rules",
    "requests.statuses",
    "requests.turn_origins",
    "requests.turn_types",
    "responses.statuses",
    "responses.stop_reasons",
    "responses.stream_block_types",
    "sessions.client_stages",
];

#[tokio::test]
async fn table_specs_capture_table_not_carried_is_named_as_left_behind() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let mut accounted_for: Vec<&str> = all_tables().map(|spec| spec.name).collect();
    accounted_for.push(super::sent_messages::SENT_MESSAGES);
    accounted_for.extend(super::findings::TABLES);
    accounted_for.extend(CAPTURE_TABLES_LEFT_BEHIND);
    accounted_for.extend(FIXED_VOCABULARIES);

    let forgotten: Vec<String> = sqlx::query_scalar(
        "SELECT table_schema || '.' || table_name FROM information_schema.tables
          WHERE table_type = 'BASE TABLE'
            AND table_schema IN ('messages', 'requests', 'responses', 'sessions', 'tools')
            AND table_schema || '.' || table_name <> ALL($1)
          ORDER BY 1",
    )
    .bind(&accounted_for)
    .fetch_all(handle.pool())
    .await?;

    assert!(
        forgotten.is_empty(),
        "the reset deletes the only copy of a capture table the drain does not carry: {forgotten:?}"
    );
    Ok(())
}

#[tokio::test]
async fn table_specs_column_not_carried_is_named_as_left_behind() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let mut left_behind: BTreeMap<&str, Vec<String>> = BTreeMap::new();

    for spec in all_tables() {
        let not_carried: Vec<String> = sqlx::query_scalar(
            "SELECT column_name::text FROM information_schema.columns
              WHERE table_schema || '.' || table_name = $1 AND is_generated = 'NEVER'
                AND column_name <> 'id' AND column_name <> ALL($2)
              ORDER BY column_name",
        )
        .bind(spec.name)
        .bind(spec.columns)
        .fetch_all(handle.pool())
        .await?;
        if !not_carried.is_empty() {
            left_behind.insert(spec.name, not_carried);
        }
    }

    let named: BTreeMap<&str, Vec<String>> = LEFT_BEHIND
        .iter()
        .map(|(table, columns)| {
            (
                *table,
                columns.split_whitespace().map(str::to_owned).collect(),
            )
        })
        .collect();
    assert_eq!(
        left_behind, named,
        "a column the drain does not carry is lost when the local database is reset"
    );
    Ok(())
}
