use serde_json::json;

use super::outcome_sync_support_tests::{Env, NewRecord};

const ONE_SIDED: &str =
    include_str!("../../store/persistence/migrations/20261231230300_one_sided_labels.sql");
const OUR_MODEL: &str =
    include_str!("../../store/persistence/migrations/20261231231300_labels_of_our_own_model.sql");

#[tokio::test]
async fn a_label_without_a_writer_gets_the_writer_of_its_source() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    for (source, expected) in [
        ("operator_gold_axes", "operator"),
        ("sonnet_rejudge", "claude"),
        ("message_anchor", "code"),
        ("sent_lesson_verdict", "mixed"),
        ("never_listed", "unknown"),
    ] {
        let record = env.record(NewRecord::new("turn_judge", "sent")).await?;
        super::store(&env.handle)
            .insert_decision_outcome(record, "right", source, &json!({}))
            .await?;
        assert_eq!(env.writer(record).await?, expected, "{source}");
    }
    env.finish().await
}

#[tokio::test]
async fn a_label_nobody_gave_has_the_writer_silence() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    for (source, label, expected) in [
        ("lesson_operator_verdict", "right", "silence"),
        ("lesson_operator_verdict", "wrong", "operator"),
        ("operator_merge", "wrong", "silence"),
        ("operator_merge", "right", "operator"),
        ("operator_status_change", "wrong", "silence"),
        ("operator_status_change", "right", "session"),
        ("later_operator_turns", "right", "session"),
        ("later_operator_turns", "wrong", "session"),
    ] {
        let record = env.record(NewRecord::new("topic_assign", "chosen")).await?;
        super::store(&env.handle)
            .insert_decision_outcome(record, label, source, &json!({}))
            .await?;
        assert_eq!(env.writer(record).await?, expected, "{source} {label}");
    }
    env.finish().await
}

#[tokio::test]
async fn labels_stored_before_the_writer_silence_get_it_from_the_migration() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let start = ONE_SIDED.find("UPDATE decisions.outcomes o");
    let rewrite = start.and_then(|at| ONE_SIDED[at..].split(';').next());
    let rewrite = rewrite.ok_or_else(|| anyhow::anyhow!("the migration rewrites no labels"))?;
    let mut stored = Vec::new();
    for (source, label, before, after) in [
        ("lesson_operator_verdict", "right", "operator", "silence"),
        ("lesson_operator_verdict", "wrong", "operator", "operator"),
        ("operator_merge", "wrong", "operator", "silence"),
        ("operator_status_change", "wrong", "session", "silence"),
        ("operator_status_change", "right", "session", "session"),
        ("later_operator_turns", "wrong", "operator", "session"),
        ("hand_verdict", "right", "operator", "operator"),
    ] {
        let record = env.record(NewRecord::new("topic_assign", "chosen")).await?;
        sqlx::query(
            "INSERT INTO decisions.outcomes (record_id, label, label_source, writer)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(record)
        .bind(label)
        .bind(source)
        .bind(before)
        .execute(env.handle.pool())
        .await?;
        stored.push((record, source, label, after));
    }
    sqlx::query(rewrite).execute(env.handle.pool()).await?;
    for (record, source, label, after) in stored {
        assert_eq!(env.writer(record).await?, after, "{source} {label}");
    }
    env.finish().await
}

#[tokio::test]
async fn labels_our_model_wrote_before_it_had_a_writer_get_it_from_the_migration()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let start = OUR_MODEL.find("UPDATE decisions.outcomes");
    let rewrite = start.and_then(|at| OUR_MODEL[at..].split(';').next());
    let rewrite = rewrite.ok_or_else(|| anyhow::anyhow!("the migration rewrites no labels"))?;
    let record = env.record(NewRecord::new("lesson_supply", "sent")).await?;
    sqlx::query(
        "INSERT INTO decisions.outcomes (record_id, label, label_source, writer)
         SELECT $1, label, source, writer
           FROM unnest(ARRAY['right', 'right', 'right', 'wrong', 'right'],
                       ARRAY['sent_lesson_verdict', 'supplied_card_verdict', 'held_lesson_verdict',
                             'sent_lesson_verdict', 'never_listed'],
                       ARRAY['unknown', 'unknown', 'mixed', 'claude', 'unknown'])
             AS l(label, source, writer)",
    )
    .bind(record)
    .execute(env.handle.pool())
    .await?;
    sqlx::query(rewrite).execute(env.handle.pool()).await?;
    let writers: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT label_source, label, writer FROM decisions.outcomes
          WHERE record_id = $1 ORDER BY label_source, label",
    )
    .bind(record)
    .fetch_all(env.handle.pool())
    .await?;
    let writers: Vec<(&str, &str, &str)> = writers
        .iter()
        .map(|(source, label, writer)| (source.as_str(), label.as_str(), writer.as_str()))
        .collect();
    assert_eq!(
        writers,
        [
            ("held_lesson_verdict", "right", "mixed"),
            ("never_listed", "right", "unknown"),
            ("sent_lesson_verdict", "right", "our_model"),
            ("sent_lesson_verdict", "wrong", "claude"),
            ("supplied_card_verdict", "right", "our_model"),
        ]
    );
    let exported = super::store(&env.handle)
        .export_decisions(chrono::DateTime::UNIX_EPOCH, Some("lesson_supply"), true)
        .await?;
    let named = exported[0]["outcomes"].as_array().map_or(0, |all| {
        all.iter().filter(|o| o["writer"].is_string()).count()
    });
    assert_eq!(named, 5, "{exported:?}");
    env.finish().await
}

#[tokio::test]
async fn one_query_selects_a_points_labels_without_the_ones_a_decision_model_wrote()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let mut records = Vec::new();
    for _ in 0..5 {
        records.push(env.record(NewRecord::new("lesson_supply", "sent")).await?);
    }
    sqlx::query(
        "INSERT INTO decisions.outcomes (record_id, label, label_source, writer)
         SELECT record, 'right', source, writer
           FROM unnest($1::bigint[],
                       ARRAY['sent_lesson_verdict', 'sent_lesson_verdict', 'held_lesson_verdict',
                             'hand_verdict', 'sent_lesson_verdict'],
                       ARRAY['jev', 'claude', 'mixed', 'operator', 'our_model']) AS l(record, source, writer)",
    )
    .bind(&records)
    .execute(env.handle.pool())
    .await?;
    let writers: Vec<String> = sqlx::query_scalar(
        "SELECT writer FROM decisions.labels
          WHERE point = 'lesson_supply' AND not_by_jev ORDER BY writer",
    )
    .fetch_all(env.handle.pool())
    .await?;
    assert_eq!(writers, ["claude", "operator"]);
    env.finish().await
}

#[tokio::test]
async fn a_label_drawn_from_several_verdicts_is_a_decision_models_when_one_of_them_is()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    for (verdicts, expected) in [
        (vec![("claude/sonnet", false)], "claude"),
        (
            vec![("claude/sonnet", false), ("typesafe/jev-1.14", false)],
            "jev",
        ),
        (vec![("typesafe/jev-1.14", true)], "operator"),
        (vec![("recall_tag", false)], "code"),
        (vec![("local/small-judge-1", false)], "our_model"),
        (vec![("local/small-judge-1", true)], "operator"),
        (
            vec![
                ("claude/sonnet", false),
                ("typesafe/jev-1.14", false),
                ("local/small-judge-1", false),
            ],
            "our_model",
        ),
        (vec![("someone/else", false)], "unknown"),
    ] {
        let (models, hands): (Vec<&str>, Vec<bool>) = verdicts.into_iter().unzip();
        let found: String = sqlx::query_scalar(
            "SELECT decisions.one_writer(array_agg(decisions.verdict_writer(m, h)))
               FROM unnest($1::text[], $2::boolean[]) AS v(m, h)",
        )
        .bind(&models)
        .bind(&hands)
        .fetch_one(env.handle.pool())
        .await?;
        assert_eq!(found, expected, "{models:?}");
    }
    env.finish().await
}
