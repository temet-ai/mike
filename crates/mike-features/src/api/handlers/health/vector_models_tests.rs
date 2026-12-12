use super::*;
use crate::analysis::embeddings::VerifiedRecord;

fn row(table: &str, total: i64, other: i64, owed: i64, since: DateTime<Utc>) -> VectorModelRow {
    VectorModelRow {
        table_name: table.to_owned(),
        record_model: "embeddinggemma".to_owned(),
        record_since: since,
        rows_total: total,
        rows_other_model: other,
        rows_owed: owed,
    }
}

fn verified() -> RecordStatus {
    RecordStatus::Verified(VerifiedRecord {
        record_id: 2,
        model: "embeddinggemma".to_owned(),
        url: "http://embedder".to_owned(),
        chunk_max_chars: 1500,
        dim: 768,
    })
}

fn probe(rows: Vec<VectorModelRow>) -> VectorModelsProbe {
    VectorModelsProbe {
        enabled: true,
        status: verified(),
        report: RecordReport {
            sampled_at: Some(Utc::now()),
            vector_models: rows,
            ..RecordReport::default()
        },
    }
}

#[test]
fn vector_models_fact_degraded_names_table_and_count() -> anyhow::Result<()> {
    let now = Utc::now();
    let old = now - chrono::Duration::days(30);
    let fact = vector_models_fact(
        &probe(vec![
            row("memory.lessons", 4101, 1416, 8, old),
            row("memory.session_embeddings", 20068, 0, 0, old),
        ]),
        now,
    )
    .ok_or_else(|| anyhow::anyhow!("no fact"))?;
    assert_eq!(fact.id, "vector_models");
    assert_eq!(fact.state, CapabilityState::Degraded);
    assert!(
        fact.detail.contains("memory.lessons: 8 of 4101"),
        "{}",
        fact.detail
    );
    assert!(
        !fact.detail.contains("session_embeddings"),
        "{}",
        fact.detail
    );
    Ok(())
}

#[test]
fn vector_models_fact_active_when_only_left_out_rows() -> anyhow::Result<()> {
    let now = Utc::now();
    let old = now - chrono::Duration::days(30);
    let fact = vector_models_fact(
        &probe(vec![
            row("memory.operator_turn_chunks", 271_439, 6349, 0, old),
            row("memory.semantic_items", 55129, 14234, 0, old),
            row("memory.lessons", 4101, 1408, 0, old),
        ]),
        now,
    )
    .ok_or_else(|| anyhow::anyhow!("no fact"))?;
    assert_eq!(fact.state, CapabilityState::Active);
    assert!(
        fact.detail
            .contains("memory.operator_turn_chunks: 6349 of 271439"),
        "{}",
        fact.detail
    );
    Ok(())
}

#[test]
fn vector_models_fact_active_while_owed_rows_are_inside_one_sweep() -> anyhow::Result<()> {
    let now = Utc::now();
    let fact = vector_models_fact(&probe(vec![row("memory.lessons", 10, 10, 10, now)]), now)
        .ok_or_else(|| anyhow::anyhow!("no fact"))?;
    assert_eq!(fact.state, CapabilityState::Active);
    Ok(())
}

#[test]
fn vector_models_fact_degraded_when_machine_is_off_record() -> anyhow::Result<()> {
    let probe = VectorModelsProbe {
        status: RecordStatus::OffRecord {
            reason: "canaries disagree".to_owned(),
        },
        ..probe(Vec::new())
    };
    let fact = vector_models_fact(&probe, Utc::now()).ok_or_else(|| anyhow::anyhow!("no fact"))?;
    assert_eq!(fact.state, CapabilityState::Degraded);
    assert!(fact.detail.contains("writes no vectors"), "{}", fact.detail);
    assert!(fact.fix.contains("adopt"), "{}", fact.fix);
    Ok(())
}

#[test]
fn vector_models_fact_absent_when_embedding_disabled() {
    let probe = VectorModelsProbe {
        enabled: false,
        ..probe(Vec::new())
    };
    assert!(vector_models_fact(&probe, Utc::now()).is_none());
}
