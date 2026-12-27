use chrono::{Duration, Utc};
use sqlx::PgPool;

use super::{Candidates, candidates_after};
use crate::judge_worker::ownership_test_support::seed_turns;
use crate::store::persistence::test_support::TestDb;

const LEAVE_OUT: &str = "WITH batch AS (
         INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
         VALUES ('test', '{}', '{}', 'test') RETURNING id
     )
     INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
     SELECT t.session_id, t.id, 'probe_prompt', batch.id
       FROM batch, memory.operator_turns t WHERE t.id = $1";

const STARTED_BY_AN_AGENT: &str = "UPDATE requests.requests r SET claude_code_agent_id = 'a1'
       FROM memory.operator_turns t WHERE r.id = t.start_request_id AND t.id = $1";

const SENT_BY_A_PEER: &str =
    "UPDATE memory.turn_facts SET prompt_kind = 'peer-message' WHERE operator_turn_id = $1";

const STILL_PENDING: &str =
    "UPDATE memory.turn_facts SET next_state = 'pending' WHERE operator_turn_id = $1";

const CLOSED_LONG_AGO: &str = "UPDATE memory.operator_turns
        SET created_at = now() - interval '11 days', closed_at = now() - interval '10 days'
      WHERE id = $1";

const ASKED_LIVE_NOW: &str = "INSERT INTO decisions.opportunities
         (id, point, variant, subject_key, group_key, eligibility, session_id,
          operator_turn_id, first_asked_at, known_until)
     SELECT gen_random_uuid(), 'turn_judge', 'turn_judge_stop_v1', 'turn:' || t.id, 'g',
            'eligible', t.session_id, t.id, now(), t.closed_at
       FROM memory.operator_turns t WHERE t.id = $1";

const CONTINUES_ANOTHER_SESSION: &str = "UPDATE sessions.sessions s SET parent_session_id = p.id
       FROM memory.operator_turns t, sessions.sessions p
      WHERE t.id = $1 AND s.id = t.session_id AND p.project_id = s.project_id AND p.id <> s.id";

const JUDGED_TURNS_THAT_STAND: &str = "SELECT t.id, decisions.learning_group(t.session_id)
       FROM memory.operator_turns t
      WHERE t.id = ANY($1) AND decisions.learning_judged_turn_stands(t.id)
      ORDER BY t.id";

async fn change(pool: &PgPool, turn: i64, statement: &'static str) -> anyhow::Result<()> {
    let changed = sqlx::query(statement).bind(turn).execute(pool).await?;
    anyhow::ensure!(changed.rows_affected() == 1, "nothing changed: {statement}");
    Ok(())
}

#[test]
fn a_page_of_refused_turns_names_the_last_one_and_only_an_empty_page_ends_the_scan() {
    let refused = Candidates::of(vec![(4, None), (9, None)]);
    assert_eq!((refused.last, refused.standing), (Some(9), Vec::new()));

    let mixed = Candidates::of(vec![(11, Some("session:3".to_owned())), (12, None)]);
    assert_eq!(mixed.last, Some(12));
    assert_eq!(mixed.standing, [(11, "session:3".to_owned())]);

    assert_eq!(Candidates::of(Vec::new()), Candidates::default());
}

#[tokio::test]
async fn pages_pass_refused_turns_and_reach_every_later_turn_that_stands() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_isolated().await?;
    let persist = db.persist().await?;
    let turns = seed_turns(&persist, 8).await?;
    let [
        left_out,
        by_agent,
        by_peer,
        stands,
        pending,
        old,
        asked,
        newest,
    ] = turns[..]
    else {
        anyhow::bail!("eight turns are seeded");
    };
    let pool = persist.pool();
    for (turn, statement) in [
        (left_out, LEAVE_OUT),
        (by_agent, STARTED_BY_AN_AGENT),
        (by_peer, SENT_BY_A_PEER),
        (pending, STILL_PENDING),
        (old, CLOSED_LONG_AGO),
        (asked, CLOSED_LONG_AGO),
        (asked, ASKED_LIVE_NOW),
        (newest, CONTINUES_ANOTHER_SESSION),
    ] {
        change(pool, turn, statement).await?;
    }

    let since = Utc::now() - Duration::days(3);
    let mut after = 0;
    let mut pages = Vec::new();
    let mut found = Vec::new();
    loop {
        let page = candidates_after(&persist, since, after, 2).await?;
        let Some(last) = page.last else {
            break;
        };
        anyhow::ensure!(last > after, "the scan went back from {after} to {last}");
        after = last;
        let standing: Vec<i64> = page.standing.iter().map(|(turn, _)| *turn).collect();
        pages.push((last, standing));
        found.extend(page.standing);
    }
    assert_eq!(
        pages,
        [
            (by_agent, vec![]),
            (stands, vec![stands]),
            (asked, vec![asked]),
            (newest, vec![newest]),
        ]
    );
    let judged: Vec<(i64, String)> = sqlx::query_as(JUDGED_TURNS_THAT_STAND)
        .bind(vec![left_out, by_agent, by_peer, stands, asked, newest])
        .fetch_all(pool)
        .await?;
    assert_eq!(found, judged);
    persist.pool().close().await;
    db.cleanup().await
}
