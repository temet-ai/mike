use chrono::{DateTime, Duration, Utc};

use super::evidence_store::Today;
use super::population::{Opportunity, population};
use super::run_store::Asked;
use crate::store::persistence::test_support::TestDb;

const EXAMPLES_AND_CALLS: &str = r#"
WITH due AS MATERIALIZED (
    SELECT n, gen_random_uuid() AS id, name, $2::timestamptz + (n-1) * interval '1 second' AS at
      FROM unnest(ARRAY['answered', 'replayed', 'timeout', 'withdrawn', 'other_choices',
                        'reordered', 'disputed', 'retries', 'too_early', 'same', 'same',
                        'fit_only', 'new_version', 'blocked_axis', 'late_measured',
                        'same_slots', 'new_criteria', 'overridden',
                        'backfill', 'shadow', 'settled', 'dropped', 'other_axis', 'outside'])
           WITH ORDINALITY AS t(name, n)
), opportunities AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, reason, first_asked_at, known_until,
            mode, origin)
    SELECT id, $1, 'v1', name, 'group:' || name,
           CASE name WHEN 'settled' THEN 'settled_by_rule' ELSE 'eligible' END, 'test', at, at,
           CASE name WHEN 'shadow' THEN 'shadow' ELSE 'on' END,
           CASE name WHEN 'backfill' THEN 'backfill' ELSE 'live' END
      FROM due
), items AS (
    INSERT INTO decisions.items
           (opportunity_id, question_key, axis, item_key, position, target_type, options, left_out_by,
            session_id, group_key)
    SELECT id, 'which', CASE name WHEN 'other_axis' THEN 'other' ELSE 'which' END, name, 0,
           CASE WHEN name IN ('other_choices', 'reordered', 'same_slots', 'new_criteria') THEN 'choice' ELSE 'yes_no' END,
           CASE name WHEN 'other_choices' THEN '["a","c"]'::jsonb
                     WHEN 'reordered' THEN '["b","a"]'::jsonb
                     WHEN 'same_slots' THEN '["a","b"]'::jsonb
                     WHEN 'new_criteria' THEN '["a","b"]'::jsonb END,
           CASE name WHEN 'dropped' THEN 'filter' END,
           CASE WHEN name IN ('timeout', 'replayed') THEN 77733311 END,
           CASE name WHEN 'replayed' THEN 'item_group:replayed' END
      FROM due
    RETURNING id, opportunity_id
), snapshots AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, features, questions)
    SELECT id, 'snapshot',
           CASE name WHEN 'same_slots' THEN '{"which":{"opt/a/fit":0,"opt/b/fit":1}}'::jsonb
                     ELSE '{"which":{"opt/a/fit":1,"opt/b/fit":0}}'::jsonb END,
           '{"which":{"type":"choice","criteria":{"a":"one","b":"two"}}}'
      FROM due WHERE name IN ('reordered', 'same_slots', 'new_criteria')
), attempts AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
    SELECT gen_random_uuid(), d.id, 'active', 'fresh',
           CASE d.name WHEN 'timeout' THEN 'timeout' ELSE 'answered' END, 'local/test',
           CASE WHEN d.name IN ('replayed', 'late_measured') THEN 'previous' ELSE 'today+other_axes' END, d.at
      FROM due d
     CROSS JOIN LATERAL generate_series(1, CASE d.name WHEN 'retries' THEN 2 ELSE 1 END)
    RETURNING id, opportunity_id, asked_at
), answers AS (
    INSERT INTO decisions.attempt_answers (attempt_id, item_id, opportunity_id, method, decides, answer)
    SELECT a.id, i.id, d.id, 'local_model', true,
           CASE WHEN d.name IN ('other_choices', 'reordered', 'same_slots', 'new_criteria') THEN 'a'
                WHEN row_number() OVER (PARTITION BY d.id ORDER BY a.id) = 2 THEN 'true'
                ELSE 'false' END
      FROM attempts a
      JOIN due d ON d.id = a.opportunity_id
      JOIN items i ON i.opportunity_id = d.id
     WHERE d.name <> 'timeout'
), effects AS (
    INSERT INTO decisions.effects
           (attempt_id, item_id, opportunity_id, consumer, action, effective, status, decided_at, overridden_by)
    SELECT a.id, i.id, d.id, 'caller', 'none', 'true', 'no_action', d.at,
           CASE d.name WHEN 'overridden' THEN 'safety' END
      FROM attempts a
      JOIN due d ON d.id = a.opportunity_id
      JOIN items i ON i.opportunity_id = d.id
     WHERE d.name IN ('answered', 'overridden')
), sources AS (
    INSERT INTO decisions.learning_sources
           (point, axis, source, version, writer, role, observes, reason, measured_outcome_version)
    VALUES ($1, '*', 'observed', 1, 'session', 'fit', 'observed outcome', 'test', 1),
           ($1, '*', 'fit_only', 1, 'session', 'fit', 'hint', 'test', DEFAULT),
           ($1, '*', 'new_version', 2, 'session', 'fit', 'changed extractor', 'test', 1),
           ($1, '*', 'blocked_axis', 1, 'session', 'fit', 'other axes', 'test', 1),
           ($1, 'which', 'blocked_axis', 1, 'session', 'fit', 'hint for this axis', 'test', DEFAULT)
), examples AS (
    INSERT INTO decisions.learning_examples
           (point, variant, axis, item_key, group_key, decided_at, available_at, features, target,
            writer, source, source_version, source_key, revision, withdrawn)
    SELECT $1, 'v1', 'which', d.name, 'family:' || d.name, d.at,
           CASE d.name WHEN 'too_early' THEN d.at + interval '1 day' ELSE d.at END,
           CASE WHEN d.name IN ('other_choices', 'reordered', 'same_slots', 'new_criteria')
                THEN '{"opt/a/fit":1,"opt/b/fit":0}'::jsonb ELSE '{}'::jsonb END,
           CASE WHEN d.name IN ('other_choices', 'reordered', 'same_slots', 'new_criteria') THEN 'a'
                WHEN d.name = 'disputed' AND ncopy = 2 THEN 'false' ELSE 'true' END,
           'session', CASE WHEN d.name IN ('fit_only', 'new_version', 'blocked_axis') THEN d.name
                           WHEN d.name = 'disputed' AND ncopy = 2 THEN 'fit_only'
                           WHEN d.name = 'late_measured' AND ncopy = 1 THEN 'fit_only'
                           ELSE 'observed' END,
           CASE d.name WHEN 'new_version' THEN 2 ELSE 1 END,
           CASE d.name WHEN 'disputed' THEN ncopy::text ELSE d.name END,
           CASE d.name WHEN 'withdrawn' THEN ncopy ELSE 1 END, d.name = 'withdrawn' AND ncopy = 2
      FROM due d
     CROSS JOIN LATERAL generate_series(1, CASE WHEN d.name IN ('disputed', 'withdrawn', 'late_measured')
                                               THEN 2 ELSE 1 END) ncopy
     WHERE n <= 18 AND n <> 11 AND name <> 'timeout'
     ORDER BY n, ncopy
    RETURNING id, item_key, revision, source
), questions AS (
    INSERT INTO decisions.learning_texts (example_id, ask, expires_at)
    SELECT id, jsonb_build_object('questions', jsonb_build_object(
                   'which', jsonb_build_object('type', 'choice', 'criteria', jsonb_build_object(
                       'a', 'one', 'b', CASE item_key WHEN 'new_criteria' THEN 'three' ELSE 'two' END)))),
           'infinity'::timestamptz
      FROM examples WHERE item_key IN ('reordered', 'new_criteria')
)
INSERT INTO decisions.learning_replays (example_id, model, answer)
SELECT id, 'today applied', 'true' FROM examples
 WHERE item_key IN ('replayed', 'withdrawn', 'retries', 'late_measured', 'overridden')
   AND revision = 1 AND source = 'observed'
"#;

const DEFAULT_RULE: &str = "
WITH due AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    SELECT gen_random_uuid(), 'log_group', 'log_group_template_v1', name, name, 'eligible', $1, $1
      FROM unnest(ARRAY['fallback', 'old', 'student']) AS name
    RETURNING id, subject_key
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT id, 'same', 'same', subject_key, 0, 'yes_no' FROM due
    RETURNING id, opportunity_id, item_key
), attempts AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
    SELECT gen_random_uuid(), id, 'active', 'rule', 'answered', 'rule/default',
           CASE subject_key WHEN 'old' THEN 'rule/default@10' ELSE 'rule/default@1+student' END, $1
      FROM due
    RETURNING id, opportunity_id
)
INSERT INTO decisions.attempt_answers
       (attempt_id, item_id, opportunity_id, method, decides, answer)
SELECT a.id, i.id, i.opportunity_id,
       CASE i.item_key WHEN 'student' THEN 'learned' ELSE 'rule' END, true, 'false'
  FROM items i JOIN attempts a USING (opportunity_id)";

fn check_rows(rows: &[Opportunity]) {
    let keys = rows
        .iter()
        .map(|item| item.item_key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        [
            "answered",
            "replayed",
            "timeout",
            "withdrawn",
            "other_choices",
            "reordered",
            "disputed",
            "retries",
            "too_early",
            "same",
            "same",
            "fit_only",
            "new_version",
            "blocked_axis",
            "late_measured",
            "same_slots",
            "new_criteria",
            "overridden",
        ]
    );
    assert!(rows[0].yes_no);
    assert_eq!(rows[0].group_keys, ["family:answered", "group:answered"]);
    assert_eq!(rows[0].answer.as_deref(), Some("false"));
    assert_eq!(rows[0].effective.as_deref(), Some("true"));
    assert_eq!(rows[0].status.as_deref(), Some("no_action"));
    assert_eq!(rows[1].answer.as_deref(), Some("true"));
    assert_eq!(rows[1].status.as_deref(), Some("replayed"));
    assert_eq!(
        rows[1].group_keys,
        ["session:77733311", "family:replayed", "item_group:replayed"]
    );
    assert_eq!(rows[2].answer, None);
    assert_eq!(rows[2].group_keys, ["session:77733311", "group:timeout"]);
    check_unanswered_and_missing(rows);
}

fn check_unanswered_and_missing(rows: &[Opportunity]) {
    assert!(!rows[5].yes_no);
    assert_eq!(rows[5].effective, None);
    assert_eq!(rows[7].answer, None);
    assert_eq!(rows[14].status.as_deref(), Some("replayed"));
    assert_eq!(rows[17].status.as_deref(), Some("overridden"));
    assert_eq!(rows[17].answer, None);
    assert_eq!(rows[17].effective, None);
    let matched = rows
        .iter()
        .filter(|item| item.example_id.is_some())
        .map(|item| item.item_key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        matched,
        [
            "answered",
            "replayed",
            "reordered",
            "retries",
            "late_measured",
            "overridden"
        ]
    );
}

#[tokio::test]
async fn population_without_reliable_pairs_keeps_the_full_denominator() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    let asked = Asked {
        point: "population_test".to_owned(),
        variant: "v1".to_owned(),
        axis: "which".to_owned(),
        newest_example: 0,
    };
    let from: DateTime<Utc> = "2026-01-01T00:00:00Z".parse()?;
    sqlx::query(EXAMPLES_AND_CALLS)
        .bind(&asked.point)
        .bind(from)
        .execute(persist.pool())
        .await?;
    let today = Today {
        model: "today".to_owned(),
        as_replayed: "today applied".to_owned(),
    };
    let through = from + Duration::seconds(22);
    let rows = population(&persist, &asked, &today, from, through).await?;
    let by_rule = Asked {
        point: "log_group".to_owned(),
        variant: "log_group_template_v1".to_owned(),
        axis: "same".to_owned(),
        newest_example: 0,
    };
    sqlx::query(DEFAULT_RULE)
        .bind(from)
        .execute(persist.pool())
        .await?;
    let rule = Today {
        model: "rule/default@1".to_owned(),
        as_replayed: String::new(),
    };
    let defaults = population(&persist, &by_rule, &rule, from, through).await?;
    db.cleanup().await?;
    check_rows(&rows);
    assert_eq!(defaults.len(), 3);
    for item in defaults {
        let fallback = item.item_key == "fallback";
        assert_eq!(item.answer.as_deref(), fallback.then_some("false"));
        assert_eq!(item.effective, None);
    }
    Ok(())
}
