use mike::lesson_proposer::{ProposerSettings, run_tick};

use crate::turn_facts::{Fixture, NewTurn, Req, attach, fixture, insert_request, insert_turn};

use super::support::{Relate, Rig, Scripted, Shape};

const GENERAL: &str = "Run the tests before claiming they pass.";

async fn interjection(f: &Fixture, base_id: i64) -> anyhow::Result<i64> {
    insert_request(f, &Req::primary(base_id, 0, "TemeT: review the change")).await?;
    let turn = insert_turn(f, &NewTurn::closed(base_id, base_id, 0, 30)).await?;
    attach(f, turn, &[base_id]).await?;
    let words = "why are you as a reviewer rerunning tests";
    insert_request(f, &Req::primary(base_id + 1, 40, words)).await?;
    sqlx::query(
        "UPDATE sessions.sessions
            SET launcher = 'temet_work', launcher_rule = 'temet_cwd',
                launched_for = '{\"stage\": \"review\", \"role\": \"reviewer\"}'
          WHERE id = $1",
    )
    .bind(f.session_id)
    .execute(f.handle.pool())
    .await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.interjections
                (session_id, request_id, text, kind, probability, classified_at)
         VALUES ($1, $2, $3, 'stage_correction', 0.65, now())
         RETURNING id",
    )
    .bind(f.session_id)
    .bind(base_id + 1)
    .bind(words)
    .fetch_one(f.handle.pool())
    .await?)
}

pub(super) async fn general_lesson(f: &Fixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons
            (project_id, kind_id, text, text_sha256, stage_id, source_id,
             embedding, embedding_model, embedded_at)
         SELECT $1, lk.id, $2, decode('01', 'hex'), ls.id, src.id,
                ('[1' || repeat(',0', 767) || ']')::vector, 'nomic-embed-text-v1.5', now()
           FROM memory.lesson_kinds lk, memory.lesson_stages ls, memory.lesson_sources src
          WHERE lk.code = 'correction' AND ls.code = 'long_term' AND src.code = 'judge'
         RETURNING id",
    )
    .bind(f.project_id)
    .bind(GENERAL)
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_stage_correction_becomes_a_lesson_for_that_stage_alone() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let interjection = interjection(&f, 61_000).await?;
    let general = general_lesson(&f).await?;
    let scripted = Scripted {
        relate: Relate::Skip,
        shape: Shape::TwoRules,
        home: "memory",
    };
    let settings = ProposerSettings {
        auto_promote_min_evidence: 1,
        ..ProposerSettings::default()
    };
    let rig = Rig::new(scripted, settings).await?;

    let report = run_tick(&rig.deps(&f.handle)).await;
    assert_eq!(
        (report.candidates, report.created, report.promoted),
        (1, 1, 1),
        "{report:?}"
    );
    let again = run_tick(&rig.deps(&f.handle)).await;
    assert_eq!((again.candidates, again.created), (0, 0), "{again:?}");

    let made: Vec<(i64, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT e.interjection_id, st.code, l.audience, l.audience_role
           FROM memory.lesson_proposal_evidence e
           JOIN memory.lessons l ON l.id = e.lesson_id
           JOIN memory.lesson_stages st ON st.id = l.stage_id
          WHERE l.id <> $1",
    )
    .bind(general)
    .fetch_all(f.handle.pool())
    .await?;
    assert_eq!(
        made,
        vec![(
            interjection,
            "daily".to_owned(),
            Some("stage_role".to_owned()),
            Some("temet_work:reviewer".to_owned())
        )]
    );
    let untouched: String = sqlx::query_scalar("SELECT text FROM memory.lessons WHERE id = $1")
        .bind(general)
        .fetch_one(f.handle.pool())
        .await?;
    assert_eq!(untouched, GENERAL);
    f.db.cleanup().await?;
    Ok(())
}
