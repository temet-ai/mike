use chrono::Utc;
use mike::lesson_proposer::finish_checks::dry_run;
use mike::lesson_proposer::finish_checks::groups::Outcome;
use mike::lesson_proposer::{ProposerSettings, run_tick};
use mike::store::persistence::dossier_repo::DossierPersist as _;

use crate::turn_facts::{
    Fixture, NewTurn, Req, fixture, insert_request_in, insert_session, insert_text_block,
    insert_turn_in, sample_row,
};

use super::interjection_tests::general_lesson;
use super::support::{Relate, Rig, Scripted, Shape};

const RELATE: &str = "You decide how one new lesson relates";
const FIND: &str = "You read one find from a check";

async fn says(f: &Fixture, turn: i64, request: i64, answer: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE requests.requests SET operator_turn_id = $1 WHERE id = $2")
        .bind(turn)
        .bind(request)
        .execute(f.handle.pool())
        .await?;
    insert_text_block(f, request, 0, answer).await
}

async fn left_out(f: &Fixture, session: i64, base_id: i64) -> anyhow::Result<i64> {
    for (id, at, prompt) in [(base_id, 0, "Rename the button"), (base_id + 1, 40, "")] {
        let at = at + base_id - 71_000;
        insert_request_in(f, session, &Req::primary(id, at, prompt)).await?;
    }
    let at = base_id - 71_000;
    let said_done = NewTurn::closed(base_id, base_id, at, at + 30);
    let said_done = insert_turn_in(f, session, &said_done).await?;
    says(f, said_done, base_id, "Renamed.").await?;
    let check = NewTurn {
        final_text: Some("Let me look."),
        ..NewTurn::closed(base_id + 1, base_id + 1, at + 40, at + 60)
    };
    let turn = insert_turn_in(f, session, &check).await?;
    says(f, turn, base_id + 1, "One thing was missing: the guide.").await?;
    f.handle
        .dossier()
        .upsert_turn_facts(&[sample_row(turn, session, Utc::now())])
        .await?;
    sqlx::query("UPDATE memory.turn_facts SET finish_check = 'found' WHERE operator_turn_id = $1")
        .bind(turn)
        .execute(f.handle.pool())
        .await?;
    Ok(turn)
}

async fn rig(relate: Relate) -> anyhow::Result<Rig> {
    let scripted = Scripted {
        relate,
        shape: Shape::TwoRules,
        home: "memory",
    };
    let settings = ProposerSettings {
        auto_promote_min_evidence: 1,
        ..ProposerSettings::default()
    };
    Rig::new(scripted, settings).await
}

async fn evidence(f: &Fixture) -> anyhow::Result<Vec<(i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT lesson_id, finish_check_turn_id FROM memory.lesson_proposal_evidence
          ORDER BY finish_check_turn_id",
    )
    .fetch_all(f.handle.pool())
    .await?)
}

async fn waiting(f: &Fixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM memory.lesson_proposal_jobs WHERE status = 'awaiting_repeat'",
    )
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_find_waits_until_another_session_leaves_out_the_same() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let rig = rig(Relate::Skip).await?;
    let first = left_out(&f, f.session_id, 71_000).await?;
    let again = left_out(&f, f.session_id, 71_100).await?;
    let report = run_tick(&rig.deps(&f.handle)).await;
    assert_eq!(
        (report.candidates, report.awaiting_repeat, report.created),
        (2, 2, 0),
        "{report:?}"
    );
    assert_eq!(rig.llm_calls(FIND).await, 2);
    assert_eq!(rig.llm_calls(RELATE).await, 0);
    assert_eq!(evidence(&f).await?, vec![]);
    let quiet = run_tick(&rig.deps(&f.handle)).await;
    assert_eq!((quiet.candidates, quiet.errors), (0, 0), "{quiet:?}");

    let other = insert_session(f.handle.pool(), f.project_id, Utc::now()).await?;
    let repeated = left_out(&f, other, 71_200).await?;
    let report = run_tick(&rig.deps(&f.handle)).await;
    assert_eq!((report.created, report.promoted), (1, 1), "{report:?}");
    let given = evidence(&f).await?;
    let lesson = given[0].0;
    assert_eq!(
        given,
        vec![(lesson, first), (lesson, again), (lesson, repeated)]
    );
    assert_eq!(waiting(&f).await?, 0);
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_lone_find_that_matches_a_lesson_gives_it_evidence_and_leaves_its_text()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let rig = rig(Relate::Update).await?;
    let lesson = general_lesson(&f).await?;
    let find = left_out(&f, f.session_id, 71_000).await?;
    let report = run_tick(&rig.deps(&f.handle)).await;
    assert_eq!((report.created, report.reinforced), (0, 1), "{report:?}");
    assert_eq!(evidence(&f).await?, vec![(lesson, find)]);
    let live: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM memory.lessons WHERE archived_at IS NULL")
            .fetch_all(f.handle.pool())
            .await?;
    assert_eq!(live, vec![lesson]);
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_dry_run_decides_as_the_worker_does_and_writes_nothing() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let rig = rig(Relate::Skip).await?;
    let other = insert_session(f.handle.pool(), f.project_id, Utc::now()).await?;
    let mut turns = Vec::new();
    for (session, base) in [(f.session_id, 71_000), (other, 71_100), (other, 71_200)] {
        turns.push(left_out(&f, session, base).await?);
    }
    let run = dry_run::run(&rig.deps(&f.handle), 10).await?;
    assert_eq!((run.finds, run.failed.len()), (3, 0), "{run:?}");
    assert_eq!(run.written.waiting, vec![]);
    let [group] = &run.written.groups[..] else {
        anyhow::bail!("expected one group: {run:?}");
    };
    assert!(matches!(group.outcome, Outcome::NewLesson { .. }));
    assert_eq!(
        group.finds.iter().map(|f| f.turn_id).collect::<Vec<_>>(),
        turns
    );
    let written: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM memory.lesson_proposal_jobs)
              + (SELECT count(*) FROM memory.lessons)",
    )
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(written, 0);

    let worker = self::rig(Relate::Skip).await?;
    let report = run_tick(&worker.deps(&f.handle)).await;
    assert_eq!((report.created, report.reinforced), (1, 1), "{report:?}");
    assert_eq!(evidence(&f).await?.len(), 3);
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_dry_run_without_embeddings_stops_before_it_asks_a_model() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let rig = rig(Relate::Skip).await?;
    left_out(&f, f.session_id, 71_000).await?;
    rig.embedding
        .apply_setting("embedding.enabled", &serde_json::json!(false));
    let run = dry_run::run(&rig.deps(&f.handle), 10).await;
    assert!(
        matches!(&run, Err(dry_run::DryRunError::Embeddings(_))),
        "{run:?}"
    );
    assert_eq!(rig.llm_calls(FIND).await, 0);
    f.db.cleanup().await?;
    Ok(())
}
