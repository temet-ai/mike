use std::collections::HashMap;

use chrono::Utc;
use sqlx::PgPool;

use super::{Page, weaker_labels_replaced};
use crate::analysis::judge::cues::Fact;
use crate::dossier::turn_receipts::effect::ShipKind;
use crate::dossier::turn_receipts::{Call, EXTRACTOR, GitEvent};
use crate::judge_worker::ownership_test_support::seed_turns;
use crate::store::persistence::test_support::TestDb;
use crate::turn_examples::live::LiveAnswers;
use crate::turn_examples::natural::Natural;
use crate::turn_examples::outcomes::{DIRECT, Made, READ, made_in};
use crate::turn_examples::sync_at;
use crate::turn_examples::tests::{bash, turn};

const COMMITS_QUIETLY: &str = "git -C /x commit -qm x && git -C /x log --oneline -1";
const SHOWS_A_COMMIT: &str = "git log --oneline -1 && ./report.sh";

fn read_again(made: Made) -> Natural {
    let turn = turn(&[bash("./ship.sh", "done")], "Pushed.", None);
    let mut natural = Natural::default();
    let made = HashMap::from([(turn.context.turn_id, made)]);
    natural.add(&turn, &LiveAnswers::default(), &made);
    natural
}

#[test]
fn a_direct_label_replaces_the_weaker_one_of_the_same_question() {
    let event = GitEvent {
        id: 4,
        kind: ShipKind::Push,
    };
    let direct = read_again(Made {
        calls: vec![Call {
            git_events: vec![event],
            ..bash("./ship.sh", "done")
        }],
        ..Made::default()
    });
    let replaced: Vec<_> = weaker_labels_replaced(&direct)
        .into_iter()
        .map(|key| (key.axis, key.item_key, key.source, key.source_key))
        .collect();
    let of_the_push = (
        "shipment_happened".to_owned(),
        "turn:9".to_owned(),
        READ.to_owned(),
        "turn:9/shipment_happened".to_owned(),
    );
    assert_eq!(replaced, [of_the_push]);

    let weaker = read_again(Made {
        likely_moved_by: Some(71),
        ..Made::default()
    });
    assert_eq!(weaker.examples.len(), 1);
    assert!(weaker_labels_replaced(&weaker).is_empty());
}

#[test]
fn a_page_of_refused_turns_still_moves_the_saved_place_down() {
    let refused = Page::of(vec![(4, None), (9, None)]);
    let expected = Page {
        lowest: 4,
        looked_at: 2,
        standing: Vec::new(),
    };
    assert_eq!(refused, Some(expected));
    assert_eq!(Page::of(Vec::new()), None);
}

async fn ran_long_ago(
    pool: &PgPool,
    (turn, days_ago): (i64, i32),
    (command, commit): (&str, &str),
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.operator_turns
            SET closed_at = now() - make_interval(days => $2), tool_call_count = 1,
                created_at = now() - make_interval(days => $2, hours => 1)
          WHERE id = $1",
    )
    .bind(turn)
    .bind(days_ago)
    .execute(pool)
    .await?;
    sqlx::query(
        "WITH used AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id,
                                     created_at)
             SELECT 'toolu_' || gen_random_uuid(), t.start_request_id, 0, 'Bash',
                    jsonb_build_object('command', $2::text), t.session_id,
                    t.closed_at - interval '30 minutes'
               FROM memory.operator_turns t WHERE t.id = $1
             RETURNING id, request_id, session_id, created_at
         ), returned AS (
             INSERT INTO tools.results (request_id, tool_use_id, ord, is_error, content,
                                        content_sha256, content_bytes, session_id, created_at)
             SELECT request_id, id, 0, false, to_jsonb(left($3, 7) || ' x'), '', 0, session_id,
                    created_at + interval '2 minutes'
               FROM used
         )
         INSERT INTO workspace.change_events
             (project_id, checkout, at, kind, session_id, paths, subject, detail)
         SELECT t.project_id, '/x', u.created_at + interval '1 minute', 'commit', t.session_id,
                '{}'::text[], 'x', jsonb_build_object('author', 'shell', 'inferred', true, 'sha', $3::text)
           FROM memory.operator_turns t, used u WHERE t.id = $1",
    )
    .bind(turn)
    .bind(command)
    .bind(commit)
    .execute(pool)
    .await?;
    Ok(())
}

async fn shipment_labels(pool: &PgPool) -> anyhow::Result<Vec<(String, String, String)>> {
    Ok(sqlx::query_as(
        "SELECT source, item_key, target FROM decisions.learning_evidence
          WHERE point = 'turn_judge' AND axis = 'shipment_happened'",
    )
    .fetch_all(pool)
    .await?)
}

#[tokio::test]
async fn older_turns_resume_from_the_last_completed_page_even_if_evidence_was_written()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_isolated().await?;
    let persist = db.persist().await?;
    let turns = seed_turns(&persist, 2).await?;
    let (committed, only_looked) = (turns[0], turns[1]);
    let (pool, now) = (persist.pool(), Utc::now());
    ran_long_ago(pool, (committed, 60), (COMMITS_QUIETLY, "1a2b3c4d5e6f")).await?;
    ran_long_ago(pool, (only_looked, 50), (SHOWS_A_COMMIT, "5d6e7f8a9b0c")).await?;

    let made = made_in(&persist, &turns).await?;
    let call = &made[&committed].calls[0];
    assert_eq!(call.git_events.len(), 1);
    assert_eq!(call.git_events[0].kind, ShipKind::Commit);
    let proof = made[&committed]
        .outcome(1, Fact::Shipment)
        .map_err(anyhow::Error::msg)?;
    assert_eq!((proof.source, proof.happened), (DIRECT, true));
    assert!(made[&only_looked].calls[0].git_events.is_empty());
    assert!(made[&only_looked].has_a_doubtful_move);

    let mut pending = super::Gathered::default();
    let page = super::page_before(&persist, now, i64::MAX)
        .await?
        .ok_or_else(|| anyhow::anyhow!("missing page"))?;
    super::look_at(
        &persist,
        page.standing,
        &mut pending,
        &mut Default::default(),
    )
    .await?;
    assert!(shipment_labels(pool).await?.is_empty());

    let first = sync_at(&persist, now).await?.earlier;
    assert_eq!((first.read, first.is_done), (2, true));
    let of_the_commit = (
        EXTRACTOR.to_owned(),
        format!("turn:{committed}"),
        "true".to_owned(),
    );
    assert_eq!(
        shipment_labels(pool).await?,
        std::slice::from_ref(&of_the_commit)
    );

    let again = sync_at(&persist, now).await?.earlier;
    assert_eq!((again.looked_at, again.is_done), (0, true));
    assert_eq!(
        shipment_labels(pool).await?,
        std::slice::from_ref(&of_the_commit)
    );

    sqlx::query("UPDATE decisions.capture_backfills SET job = 'turn_examples/old' WHERE job = $1")
        .bind(super::job())
        .execute(pool)
        .await?;
    let under_new_rules = sync_at(&persist, now).await?.earlier;
    assert_eq!((under_new_rules.read, under_new_rules.is_done), (2, true));
    assert_eq!(under_new_rules.kept.written(), 0);
    assert_eq!(shipment_labels(pool).await?, [of_the_commit]);
    persist.pool().close().await;
    db.cleanup().await
}
