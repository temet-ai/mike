use crate::store::persistence::wright_repo::WrightPersist as _;

use super::followups_tests::{CHECK, Env};

#[tokio::test]
async fn followup_handoff_skips_a_code_defect_the_repair_path_owns() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let web = env.persist.wright();
    let (problem, episode) = env.problem(CHECK, true).await?;
    let repaired = env.finding(problem, episode).await?;
    let plain = env.finding(problem, episode).await?;
    let defect = env.record("code_defect", Some("wire"), repaired).await?;
    env.file(defect).await?;
    sqlx::query(
        "INSERT INTO wright.repairs (finding_id, problem_id, owning_part, state, worktree, branch)
         VALUES ($1, $2, 'wire', 'editing', '/w', 'b')",
    )
    .bind(repaired)
    .bind(problem)
    .execute(env.persist.pool())
    .await?;
    assert!(web.next_wright_handoff().await?.is_none());
    let hardening = env.record("hardening", Some("wire"), plain).await?;
    env.file(hardening).await?;
    let next = web
        .next_wright_handoff()
        .await?
        .ok_or_else(|| anyhow::anyhow!("no handoff"))?;
    assert_eq!(next.id, hardening);
    assert_eq!(next.findings, vec![plain]);
    assert_eq!(web.wright_handoffs_today().await?, 0);
    env.hand_off(hardening).await?;
    assert_eq!(web.wright_handoffs_today().await?, 1);
    let live = web.live_wright_handoffs().await?;
    assert_eq!(
        live.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![hardening]
    );
    assert!(web.next_wright_handoff().await?.is_none());
    env.db.cleanup().await
}

#[tokio::test]
async fn followup_handoff_leaves_repair_its_part_and_skips_an_answered_root_cause()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let web = env.persist.wright();
    let (problem, episode) = env.problem(CHECK, true).await?;
    let finding = env.finding(problem, episode).await?;
    sqlx::query(
        "UPDATE wright.findings SET kind = 'code_defect', cause_established = true,
                confirmed_cause = 'reaper never closes the launch', owning_part = 'reap'
          WHERE id = $1",
    )
    .bind(finding)
    .execute(env.persist.pool())
    .await?;
    let root = env.record("root_cause", None, finding).await?;
    let repaired_part = env.record("code_defect", Some("reap"), finding).await?;
    let other_part = env.record("code_defect", Some("retro"), finding).await?;
    for id in [root, repaired_part, other_part] {
        env.file(id).await?;
    }
    let next = web
        .next_wright_handoff()
        .await?
        .ok_or_else(|| anyhow::anyhow!("no handoff"))?;
    assert_eq!(next.id, other_part);
    env.hand_off(other_part).await?;
    assert!(web.next_wright_handoff().await?.is_none());
    env.db.cleanup().await
}

#[tokio::test]
async fn followup_returned_twice_is_stuck_and_still_blocks_a_duplicate() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let web = env.persist.wright();
    let (problem, episode) = env.problem(CHECK, true).await?;
    let finding = env.finding(problem, episode).await?;
    let id = env.record("hardening", None, finding).await?;
    env.file(id).await?;
    env.hand_off(id).await?;
    assert_eq!(
        web.return_wright_followup(id, 2).await?.as_deref(),
        Some("filed")
    );
    assert_eq!(env.state_of(id).await?, ("filed".to_owned(), 1));
    env.hand_off(id).await?;
    assert_eq!(
        web.return_wright_followup(id, 2).await?.as_deref(),
        Some("stuck")
    );
    assert_eq!(env.state_of(id).await?, ("stuck".to_owned(), 2));
    assert_eq!(web.return_wright_followup(id, 2).await?, None);
    assert!(web.next_wright_handoff().await?.is_none());
    assert_eq!(env.record("hardening", None, finding).await?, id);
    assert!(
        web.mark_wright_followup_closed(id, "fixed", "merged")
            .await?
    );
    assert!(
        !web.mark_wright_followup_closed(id, "fixed", "again")
            .await?
    );
    env.db.cleanup().await
}
