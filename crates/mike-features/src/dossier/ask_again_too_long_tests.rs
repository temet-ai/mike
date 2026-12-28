use chrono::{Duration, Utc};

use super::super::ask_again_fixture::Fixture;
use super::interjection_kinds;
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::trace;
use crate::settings::SettingsOverlay;
use crate::steerer::correction_classifier::{INTERJECTION_SET, POINT};
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::interjections::refusals::AskedOf;
use crate::store::persistence::test_support::seed_final_answers;

const SAID: &str = "that was the wrong branch";

struct Interjected {
    answered_by: i64,
    request: i64,
}

async fn interjected_after(f: &Fixture, answer: &str) -> anyhow::Result<Interjected> {
    let session = f.session(Some("temet_work")).await?;
    let answered_by = f.prompt(session, 0, "Review the pull request.").await?;
    let turn: i64 = sqlx::query_scalar(
        "UPDATE memory.operator_turns SET final_assistant_text = $2
          WHERE start_request_id = $1 RETURNING id",
    )
    .bind(answered_by)
    .bind(answer)
    .fetch_one(f.persist.pool())
    .await?;
    seed_final_answers(f.persist.pool(), &[turn]).await?;
    let request = f.prompt(session, 1, SAID).await?;
    f.persist
        .dossier()
        .record_interjection(request, SAID)
        .await?;
    Ok(Interjected {
        answered_by,
        request,
    })
}

async fn the_answer_becomes(f: &Fixture, request: i64, answer: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE responses.stream_blocks
            SET content = $2, byte_size = octet_length($2),
                content_sha256 = encode(sha256(convert_to($2, 'UTF8')), 'hex')
          WHERE request_id = $1",
    )
    .bind(request)
    .bind(answer)
    .execute(f.persist.pool())
    .await?;
    Ok(())
}

async fn found_filled_held(f: &Fixture, env: &DecisionEnv) -> anyhow::Result<(u64, u64, u64)> {
    let done = interjection_kinds(env, Utc::now()).await?;
    trace::settled(&f.persist).await;
    Ok((done.found, done.classified, done.held))
}

async fn outcomes(f: &Fixture, request: i64) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT outcome FROM decisions.records WHERE request_id = $1 ORDER BY id",
    )
    .bind(request)
    .fetch_all(f.persist.pool())
    .await?)
}

async fn is_refused_by(
    f: &Fixture,
    request: i64,
    (answerer, reads_embeddings): (&str, bool),
) -> anyhow::Result<bool> {
    let asked = AskedOf {
        point: POINT,
        question_set: INTERJECTION_SET,
        answerer,
        reads_embeddings,
    };
    let refused = f
        .persist
        .dossier()
        .last_refusals(asked, Utc::now() - Duration::hours(1), &[request])
        .await?;
    Ok(refused.contains_key(&request))
}

async fn embed_the_message(f: &Fixture, request: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.operator_turn_chunks
                (turn_id, chunk_idx, chunk_role_id, chunk_text, chunk_embedding, embedding_model,
                 embedded_at)
         SELECT t.id, 0, k.id, $2, array_fill(0.1::real, ARRAY[768])::vector, 'embeddinggemma',
                now() + interval '1 minute'
           FROM memory.operator_turns t
           JOIN memory.chunk_roles k ON k.code = 'prompt'
          WHERE t.start_request_id = $1",
    )
    .bind(request)
    .bind(SAID)
    .execute(f.persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_message_too_long_to_read_is_held_until_another_model_answers() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let local = f.env_of_the_local_model();
    let long = interjected_after(&f, &"a".repeat(9_000)).await?;
    assert_eq!(found_filled_held(&f, &local).await?, (1, 0, 0));
    assert_eq!(found_filled_held(&f, &local).await?, (0, 0, 1));
    assert_eq!(outcomes(&f, long.request).await?, ["schema_error"]);
    assert_eq!(f.calls().await, 0, "no part of a long message is sent");

    let short = interjected_after(&f, "Done.").await?;
    let same_model = f.env(SettingsOverlay::default())?;
    assert_eq!(found_filled_held(&f, &same_model).await?, (1, 1, 1));
    let filled = Some("stage_correction".to_owned());
    assert_eq!(
        f.kinds_of_interjections().await?,
        vec![None, filled.clone()],
        "a held message gets no kind"
    );
    assert_eq!(outcomes(&f, long.request).await?, ["schema_error"]);
    assert_eq!(outcomes(&f, short.request).await?, ["ok"]);

    let another_model = f.env(SettingsOverlay {
        decisions_local_model: "reads-more".to_owned(),
        ..SettingsOverlay::default()
    })?;
    assert_eq!(found_filled_held(&f, &another_model).await?, (1, 1, 0));
    assert_eq!(
        f.kinds_of_interjections().await?,
        vec![filled.clone(), filled]
    );
    f.cleanup().await
}

#[tokio::test]
async fn a_message_too_long_to_read_is_asked_about_again_once_its_facts_change()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let local = f.env_of_the_local_model();
    let long = interjected_after(&f, &"a".repeat(9_000)).await?;
    assert_eq!(found_filled_held(&f, &local).await?, (1, 0, 0));

    let ours = local
        .decider(POINT)
        .map(|decider| decider.answerer_revision(INTERJECTION_SET))
        .unwrap_or_default();
    assert!(is_refused_by(&f, long.request, (ours.as_str(), true)).await?);
    assert!(!is_refused_by(&f, long.request, ("another/model", true)).await?);
    embed_the_message(&f, long.request).await?;
    assert!(!is_refused_by(&f, long.request, (ours.as_str(), true)).await?);
    assert!(is_refused_by(&f, long.request, (ours.as_str(), false)).await?);

    the_answer_becomes(&f, long.answered_by, &"a".repeat(9_500)).await?;
    assert_eq!(found_filled_held(&f, &local).await?, (1, 0, 0));
    assert_eq!(found_filled_held(&f, &local).await?, (0, 0, 1));

    the_answer_becomes(&f, long.answered_by, "Done.").await?;
    let same_model = f.env(SettingsOverlay::default())?;
    assert_eq!(found_filled_held(&f, &same_model).await?, (1, 1, 0));
    assert_eq!(
        outcomes(&f, long.request).await?,
        ["schema_error", "schema_error", "ok"]
    );
    f.cleanup().await
}
