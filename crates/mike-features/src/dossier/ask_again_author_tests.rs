use super::super::ask_again_fixture::{COMMIT, Fixture, row};
use crate::store::persistence::dossier_repo::DossierPersist as _;

async fn follow_the_author(
    f: &Fixture,
    session: i64,
    opened_by: &str,
) -> anyhow::Result<(usize, usize)> {
    sqlx::query("UPDATE memory.operator_turns SET opened_by = $2 WHERE session_id = $1")
        .bind(session)
        .bind(opened_by)
        .execute(f.persist.pool())
        .await?;
    let dossier = f.persist.dossier();
    let first = dossier
        .follow_the_author_of_directives(Some(&[session]), 10)
        .await?;
    let again = dossier
        .follow_the_author_of_directives(Some(&[session]), 10)
        .await?;
    Ok((first.len(), again.len()))
}

#[tokio::test]
async fn a_directive_of_a_prompt_the_operator_did_not_write_is_taken_back() -> anyhow::Result<()> {
    let Some(f) = Fixture::for_its_own_sessions().await? else {
        return Ok(());
    };
    let session = f.session(None).await?;
    f.prompt(session, 0, "one").await?;
    f.prompt(session, 1, COMMIT).await?;
    f.build(&[session], None).await?;
    let given = vec![row("commit allow", "open", None)];
    assert_eq!(f.directives(session).await?, given);
    let taken_back = follow_the_author(&f, session, "launcher").await?;
    assert_eq!(taken_back, (1, 0));
    assert_eq!(
        f.directives(session).await?,
        vec![row("commit allow", "withdrawn", None)]
    );
    let given_again = follow_the_author(&f, session, "operator").await?;
    assert_eq!(given_again, (1, 0));
    assert_eq!(f.directives(session).await?, given);
    f.cleanup().await
}

async fn restored_by_hand(f: &Fixture, session: i64) -> anyhow::Result<Vec<bool>> {
    Ok(sqlx::query_scalar(
        "SELECT r.restored
           FROM memory.restore_directive_withdrawals(ARRAY(
                    SELECT w.id
                      FROM memory.directive_withdrawals w
                      JOIN memory.dossier_entries e ON e.id = w.entry_id
                     WHERE e.session_id = $1 AND w.restored_at IS NULL)) r",
    )
    .bind(session)
    .fetch_all(f.persist.pool())
    .await?)
}

#[tokio::test]
async fn a_withdrawal_undone_by_hand_restores_the_row_and_stays_undone() -> anyhow::Result<()> {
    let Some(f) = Fixture::for_its_own_sessions().await? else {
        return Ok(());
    };
    let session = f.session(None).await?;
    f.prompt(session, 0, "one").await?;
    f.prompt(session, 1, COMMIT).await?;
    f.build(&[session], None).await?;
    let given = f.directives(session).await?;
    follow_the_author(&f, session, "launcher").await?;
    assert_ne!(f.directives(session).await?, given);
    assert_eq!(restored_by_hand(&f, session).await?, vec![true]);
    assert_eq!(f.directives(session).await?, given);
    let withdrawn_again = follow_the_author(&f, session, "launcher").await?;
    assert_eq!(withdrawn_again, (0, 0));
    f.cleanup().await
}

#[tokio::test]
async fn a_withdrawn_directive_that_changed_since_is_not_restored() -> anyhow::Result<()> {
    let Some(f) = Fixture::for_its_own_sessions().await? else {
        return Ok(());
    };
    let session = f.session(None).await?;
    f.prompt(session, 0, "one").await?;
    f.prompt(session, 1, COMMIT).await?;
    f.build(&[session], None).await?;
    follow_the_author(&f, session, "launcher").await?;
    sqlx::query(
        "UPDATE memory.dossier_entries SET data = data || '{\"later\": 1}'
          WHERE session_id = $1 AND kind = 'directive'",
    )
    .bind(session)
    .execute(f.persist.pool())
    .await?;
    assert_eq!(restored_by_hand(&f, session).await?, vec![false]);
    assert_eq!(
        f.directives(session).await?,
        vec![row("commit allow", "withdrawn", None)]
    );
    f.cleanup().await
}
