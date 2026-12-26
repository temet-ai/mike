use sqlx::PgPool;
use uuid::Uuid;

use crate::dossier::turn_receipts::{Receipts, Settled};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

struct Seeded {
    session: i64,
    project: i64,
    turns: Vec<(i64, i64)>,
}

async fn seeded(persist: &PersistHandle, opened_by: &[&str]) -> anyhow::Result<Seeded> {
    let uuid = Uuid::new_v4();
    let project = seed_project(persist.pool(), &format!("/turn-receipts/{uuid}")).await?;
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    let count = i64::try_from(opened_by.len())?;
    seed_session_turns(persist.pool(), &uuid.to_string(), project, count).await?;
    let opened_by: Vec<String> = opened_by.iter().map(|by| (*by).to_owned()).collect();
    let mut turns: Vec<(i64, i64)> = sqlx::query_as(
        "WITH placed AS (
             SELECT id, start_request_id,
                    row_number() OVER (ORDER BY start_request_id) AS at
               FROM memory.operator_turns WHERE session_id = $1
         ), own AS (
             UPDATE requests.requests r SET operator_turn_id = p.id
               FROM placed p WHERE r.id = p.start_request_id
         )
         UPDATE memory.operator_turns t
            SET opened_by = b.by, user_prompt = 'ask of ' || b.by,
                created_at = now() - interval '10 minutes', closed_at = now()
           FROM placed p JOIN unnest($2::text[]) WITH ORDINALITY AS b(by, at) ON b.at = p.at
          WHERE t.id = p.id
         RETURNING t.id, t.start_request_id",
    )
    .bind(session)
    .bind(&opened_by)
    .fetch_all(persist.pool())
    .await?;
    turns.sort_by_key(|turn| turn.1);
    Ok(Seeded {
        session,
        project,
        turns,
    })
}

async fn run_command(
    pool: &PgPool,
    seeded: &Seeded,
    request: i64,
    (command, output): (&str, &str),
    result_at: &str,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH used AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id,
                                     created_at)
             VALUES ('toolu_' || gen_random_uuid(), $1, 0, 'Bash',
                     jsonb_build_object('command', $2::text), $3, now() - interval '5 minutes')
             RETURNING id
         ), returned AS (
             INSERT INTO tools.results (request_id, tool_use_id, ord, is_error, content,
                                        content_sha256, content_bytes, session_id, created_at)
             SELECT $1, id, 0, false, to_jsonb($4::text), '', 0, $3, now() + $5::text::interval
               FROM used
         )
         SELECT id FROM used",
    )
    .bind(request)
    .bind(command)
    .bind(seeded.session)
    .bind(output)
    .bind(result_at)
    .fetch_one(pool)
    .await?)
}

async fn commit_named_by(
    pool: &PgPool,
    seeded: &Seeded,
    use_id: i64,
    at: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO workspace.change_events
             (project_id, checkout, at, kind, session_id, paths, subject, detail)
         VALUES ($1, '/x', now() + $2::text::interval, 'commit', $3, '{}', 'x',
                 jsonb_build_object('named_by_tool_use_id', $4::bigint))",
    )
    .bind(seeded.project)
    .bind(at)
    .bind(seeded.session)
    .bind(use_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn an_exchange_counts_the_turns_between_a_turn_and_the_message() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let persist = server.acquire().await?.persist().await?;
    let seeded = seeded(&persist, &["operator", "machine", "machine", "operator"]).await?;
    let (asked, _) = seeded.turns[0];
    let (_, message) = seeded.turns[3];
    let dossier = persist.dossier();
    let exchange = dossier
        .exchanges(&[(asked, Some(message))])
        .await?
        .remove(&asked)
        .ok_or_else(|| anyhow::anyhow!("no exchange"))?;
    assert_eq!(exchange.later_turns, 2);
    assert_eq!(exchange.later_turn_id, Some(seeded.turns[2].0));
    assert_eq!(exchange.message_by.as_deref(), Some("operator"));
    assert_eq!(exchange.earlier_request, None);
    Ok(())
}

async fn leave_out(pool: &PgPool, session: i64, turn: Option<i64>) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('left out ' || gen_random_uuid(), '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions
                (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, $2, 'scratch_project', id FROM batch",
    )
    .bind(session)
    .bind(turn)
    .execute(pool)
    .await?;
    Ok(())
}

async fn decided_from(
    pool: &PgPool,
    (session, turn): (i64, i64),
    message: Option<i64>,
    sources: serde_json::Value,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "WITH due AS (
             INSERT INTO decisions.opportunities
                 (id, point, variant, subject_key, group_key, eligibility, session_id,
                  operator_turn_id, request_id, first_asked_at, known_until)
             VALUES (gen_random_uuid(), 'turn_judge', 'v', 'turn:' || $2, 'g', 'eligible', $1, $2,
                     $3, now(), now())
             RETURNING id)
         INSERT INTO decisions.snapshots (opportunity_id, state_hash, state, sources)
         SELECT id, 'h', '{}', $4 FROM due
         RETURNING opportunity_id",
    )
    .bind(session)
    .bind(turn)
    .bind(message)
    .bind(sources)
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn words_of_a_left_out_turn_are_not_read_and_its_place_is_not_filled_by_another()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let persist = server.acquire().await?.persist().await?;
    let seeded = seeded(&persist, &["operator", "operator", "operator"]).await?;
    let [(_, _), (beside, _), (asked, _)] = seeded.turns[..] else {
        anyhow::bail!("three turns are seeded");
    };
    let read = async || -> anyhow::Result<_> {
        let mut found = persist.dossier().exchanges(&[(asked, None)]).await?;
        let exchange = found.remove(&asked);
        exchange.ok_or_else(|| anyhow::anyhow!("no exchange"))
    };
    let whole = read().await?;
    assert!(!whole.is_left_out);
    assert_eq!(whole.earlier_turn_id, Some(beside));
    assert_eq!(whole.earlier_request.as_deref(), Some("ask of operator"));
    leave_out(persist.pool(), seeded.session, Some(beside)).await?;
    let without = read().await?;
    assert_eq!(without.earlier_turn_id, Some(beside));
    assert_eq!(without.earlier_request, None);
    assert_eq!(without.answer_before, None);
    assert!(!without.is_left_out, "only its neighbour is");
    leave_out(persist.pool(), seeded.session, Some(asked)).await?;
    assert!(read().await?.is_left_out);
    Ok(())
}

#[tokio::test]
async fn a_decision_holds_left_out_text_through_any_turn_it_read() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let persist = server.acquire().await?.persist().await?;
    let seeded = seeded(&persist, &["operator", "operator", "operator"]).await?;
    let [(left_out, message), (beside, _), (judged, _)] = seeded.turns[..] else {
        anyhow::bail!("three turns are seeded");
    };
    let pool = persist.pool();
    let subject = (seeded.session, judged);
    let named = |turns: &[i64]| -> serde_json::Value {
        let one = |turn: &i64| serde_json::json!({ "kind": "turn", "id": turn.to_string() });
        turns.iter().map(one).collect()
    };
    let read_it = decided_from(pool, subject, None, named(&[judged, left_out])).await?;
    let read_another = decided_from(pool, subject, None, named(&[judged, beside])).await?;
    let about_its_message = decided_from(pool, subject, Some(message), named(&[judged])).await?;
    let does_not_say = decided_from(pool, subject, None, named(&[])).await?;
    let all = vec![read_it, read_another, about_its_message, does_not_say];
    let holds = async || -> anyhow::Result<Vec<bool>> {
        Ok(sqlx::query_scalar(
            "SELECT decisions.holds_left_out_text(x.id)
               FROM unnest($1::uuid[]) WITH ORDINALITY AS x(id, at) ORDER BY x.at",
        )
        .bind(&all)
        .fetch_all(pool)
        .await?)
    };
    assert_eq!(holds().await?, vec![false; 4]);
    leave_out(pool, seeded.session, Some(left_out)).await?;
    assert_eq!(holds().await?, vec![true, false, true, true]);
    leave_out(pool, seeded.session, None).await?;
    assert_eq!(holds().await?, vec![true; 4]);
    Ok(())
}

#[tokio::test]
async fn a_commit_proves_a_shipment_only_for_the_call_and_the_turn_that_made_it()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let persist = server.acquire().await?.persist().await?;
    let seeded = seeded(&persist, &["operator", "operator", "operator"]).await?;
    let [(own, own_at), (late, late_at), (other, other_at)] = seeded.turns[..] else {
        anyhow::bail!("three turns are seeded");
    };
    let quiet = ("./ship.sh", "done");
    let pool = persist.pool();
    let own_use = run_command(pool, &seeded, own_at, quiet, "-4 minutes").await?;
    commit_named_by(pool, &seeded, own_use, "-4 minutes").await?;
    let late_use = run_command(pool, &seeded, late_at, quiet, "-4 minutes").await?;
    commit_named_by(pool, &seeded, late_use, "5 minutes").await?;
    run_command(pool, &seeded, other_at, ("cargo test", "ok"), "5 minutes").await?;

    let calls = persist.dossier().turn_calls(&[own, late, other]).await?;
    let receipts =
        |turn: i64| Receipts::of(calls.get(&turn).map(Vec::as_slice).unwrap_or_default(), 1);
    assert_eq!(receipts(own).shipped, Settled::Happened);
    assert!(receipts(late).shipped.known().is_none());
    assert!(
        receipts(other).checked.known().is_none(),
        "a result that came after the stop proves nothing about the turn"
    );
    Ok(())
}
