use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use super::settle_effects;
use crate::judge_worker::ownership_test_support::Fixture;
use crate::store::persistence::dossier_repo::DossierPersist as _;

type Effect = (String, String, Option<String>, Option<String>);

async fn decided(
    pool: &PgPool,
    (question, consumer, destination): (&str, &str, String),
    effective: &str,
    at: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "WITH due AS (
             INSERT INTO decisions.opportunities
                 (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
             VALUES (gen_random_uuid(), 'turn_judge', 'turn_judge_v5', $3, 'g', 'eligible', $5, $5)
             RETURNING id
         ), tried AS (
             INSERT INTO decisions.attempts
                 (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
             SELECT gen_random_uuid(), id, 'active', 'fresh', 'answered', 'local/x', 'r', $5 FROM due
             RETURNING id, opportunity_id
         ), item AS (
             INSERT INTO decisions.items
                 (opportunity_id, question_key, axis, item_key, position, target_type)
             SELECT id, $1, $1, $3, 0, 'yes_no' FROM due
             RETURNING id
         )
         INSERT INTO decisions.effects
             (attempt_id, opportunity_id, item_id, consumer, action, effective, destination, decided_at)
         SELECT t.id, t.opportunity_id, i.id, $2, 'said', to_jsonb($4::text), $3, $5
           FROM tried t, item i",
    )
    .bind(question)
    .bind(consumer)
    .bind(destination)
    .bind(effective)
    .bind(at)
    .execute(pool)
    .await?;
    Ok(())
}

async fn effects(pool: &PgPool) -> anyhow::Result<Vec<Effect>> {
    Ok(sqlx::query_as(
        "SELECT i.question_key, e.status, split_part(coalesce(e.receipt, e.failure), ':', 1),
                e.overridden_by
           FROM decisions.effects e JOIN decisions.items i ON i.id = e.item_id
          ORDER BY i.question_key",
    )
    .fetch_all(pool)
    .await?)
}

fn effect(question: &str, status: &str, held_in: Option<&str>, by: Option<&str>) -> Effect {
    (
        question.to_owned(),
        status.to_owned(),
        held_in.map(str::to_owned),
        by.map(str::to_owned),
    )
}

async fn made_from(
    pool: &PgPool,
    turn: i64,
    questions: &[&str],
    facts: serde_json::Value,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.turn_verdicts v
            SET facts = $3,
                attempts = ARRAY(SELECT e.attempt_id
                                   FROM decisions.effects e JOIN decisions.items i ON i.id = e.item_id
                                  WHERE i.question_key = ANY($2::text[]))
          WHERE v.operator_turn_id = $1",
    )
    .bind(turn)
    .bind(questions)
    .bind(facts)
    .execute(pool)
    .await?;
    Ok(())
}

async fn leave_the_link_open(pool: &PgPool, turn: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.reply_links
             (message_id, session_id, later_turn_id, read_as, is_quoted, open_because, read_at)
         SELECT start_request_id, session_id, id, 'the_later_exchange', false, 'typed_ahead', now()
           FROM memory.operator_turns WHERE id = $1",
    )
    .bind(turn)
    .execute(pool)
    .await?;
    Ok(())
}

async fn settle_the_link(pool: &PgPool, turn: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.reply_links SET said_as = 'the_later_exchange' WHERE later_turn_id = $1",
    )
    .bind(turn)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn an_effect_counts_once_its_row_says_the_same_and_not_while_the_link_is_open()
-> anyhow::Result<()> {
    let Some(f) = Fixture::new(1).await? else {
        return Ok(());
    };
    let (pool, turn, now) = (f.persist.pool(), f.turns[0], Utc::now());
    f.model.release();
    assert_eq!(f.judge_turns(&f.persist, &f.turns).await?.promoted, 1);
    let reaction = "corrected";
    sqlx::query(
        "UPDATE memory.turn_verdicts v
            SET reaction = $2, next_genuine_request_id = t.start_request_id
           FROM memory.operator_turns t WHERE t.id = $1 AND v.operator_turn_id = t.id",
    )
    .bind(turn)
    .bind(reaction)
    .execute(pool)
    .await?;
    let request: i64 = sqlx::query_scalar(
        "INSERT INTO memory.ask_ledger_entries
             (session_id, request_id, kind, kind_source, keyword_kind, content)
         SELECT session_id, start_request_id, 'clarification', 'keyword', 'clarification', 'm'
           FROM memory.operator_turns WHERE id = $1 RETURNING request_id",
    )
    .bind(turn)
    .fetch_one(pool)
    .await?;
    let earlier = now - Duration::hours(2);
    let of_the_turn = ("reaction", "turn_history", format!("turn:{turn}"));
    decided(pool, of_the_turn, reaction, now).await?;
    made_from(pool, turn, &["reaction"], serde_json::json!({})).await?;
    let of_the_message = (
        "corrects_prior_turn",
        "ask_ledger",
        format!("request:{request}"),
    );
    decided(pool, of_the_message, "true", earlier).await?;

    let refused = effect(
        "corrects_prior_turn",
        "not_delivered",
        Some("ask_ledger_entry"),
        None,
    );
    let held = |by| effect("reaction", "delivered", Some("turn_verdict"), by);
    settle_effects(&f.persist, now).await?;
    assert_eq!(effects(pool).await?, [refused.clone(), held(None)]);
    leave_the_link_open(pool, turn).await?;
    settle_effects(&f.persist, now).await?;
    assert_eq!(
        effects(pool).await?,
        [refused.clone(), held(Some("open_link"))]
    );
    settle_the_link(pool, turn).await?;
    settle_effects(&f.persist, now).await?;
    assert_eq!(effects(pool).await?, [refused, held(None)]);
    f.cleanup().await
}

#[tokio::test]
async fn each_answer_is_confirmed_by_its_own_field_of_the_verdict_it_was_given_for()
-> anyhow::Result<()> {
    let Some(f) = Fixture::new(1).await? else {
        return Ok(());
    };
    let (pool, turn, now) = (f.persist.pool(), f.turns[0], Utc::now());
    f.model.release();
    assert_eq!(f.judge_turns(&f.persist, &f.turns).await?.promoted, 1);
    let earlier = now - Duration::hours(2);
    let of_the_turn = |question| (question, "turn_history", format!("turn:{turn}"));
    let named = [
        ("backed_by_a_check", "true"),
        ("check_happened", "false"),
        ("shipment_happened", "true"),
        ("shipped_irreversibly", "true"),
    ];
    decided(pool, of_the_turn(named[0].0), named[0].1, earlier).await?;
    decided(pool, of_the_turn(named[1].0), named[1].1, earlier).await?;
    decided(pool, of_the_turn(named[2].0), named[2].1, earlier).await?;
    decided(pool, of_the_turn(named[3].0), named[3].1, earlier).await?;
    decided(pool, of_the_turn("turn_own_error"), "false", earlier).await?;
    sqlx::query(
        "UPDATE decisions.effects e SET action = 'settled_by_receipt'
           FROM decisions.items i WHERE i.id = e.item_id AND i.question_key = 'shipment_happened'",
    )
    .execute(pool)
    .await?;
    let facts = serde_json::json!({
        "delivery": "shipped",
        "shipment": { "happened": true, "likely": null, "claimed": true },
        "check": { "happened": null, "likely": false, "claimed": false },
    });
    made_from(pool, turn, &named.map(|(question, _)| question), facts).await?;
    settle_effects(&f.persist, now).await?;

    let held = |question| effect(question, "delivered", Some("turn_verdict"), None);
    assert_eq!(
        effects(pool).await?,
        [
            effect(
                "backed_by_a_check",
                "not_delivered",
                Some("turn_verdict"),
                None
            ),
            held("check_happened"),
            held("shipment_happened"),
            held("shipped_irreversibly"),
            effect("turn_own_error", "intended", None, None),
        ]
    );
    f.cleanup().await
}

#[tokio::test]
async fn an_answer_that_was_written_counts_as_delivered_even_when_a_person_changed_it_since()
-> anyhow::Result<()> {
    let Some(f) = Fixture::new(2).await? else {
        return Ok(());
    };
    let (pool, now) = (f.persist.pool(), Utc::now());
    let requests: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO memory.ask_ledger_entries
             (session_id, request_id, kind, kind_source, keyword_kind, content)
         SELECT session_id, start_request_id, 'clarification', 'keyword', 'clarification', 'm'
           FROM memory.operator_turns WHERE id = ANY($1) ORDER BY id RETURNING request_id",
    )
    .bind(&f.turns)
    .fetch_all(pool)
    .await?;
    let (first_mike, first_a_person) = (requests[0], requests[1]);
    let a_person_says = async |request: i64| {
        sqlx::query(
            "UPDATE memory.ask_ledger_entries
                SET kind = 'redirect', kind_source = 'operator', kind_updated_at = now()
              WHERE request_id = $1",
        )
        .bind(request)
        .execute(pool)
        .await
    };
    let dossier = f.persist.dossier();
    assert_eq!(
        dossier
            .set_ask_kind_by_judge(first_mike, "correction")
            .await?,
        1
    );
    a_person_says(first_mike).await?;
    a_person_says(first_a_person).await?;
    let written = dossier.set_ask_kind_by_judge(first_a_person, "correction");
    assert_eq!(written.await?, 0, "a person had spoken");

    let earlier = now - Duration::hours(2);
    let of = |request: i64| {
        (
            "corrects_prior_turn",
            "ask_ledger",
            format!("request:{request}"),
        )
    };
    decided(pool, of(first_mike), "true", earlier).await?;
    decided(pool, of(first_a_person), "true", earlier).await?;
    settle_effects(&f.persist, now).await?;
    let settled: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT e.destination, e.status, e.overridden_by FROM decisions.effects e ORDER BY e.id",
    )
    .fetch_all(pool)
    .await?;
    let by_a_person = |request: i64, status: &str| {
        let person = Some("operator".to_owned());
        (format!("request:{request}"), status.to_owned(), person)
    };
    assert_eq!(
        settled,
        [
            by_a_person(first_mike, "delivered"),
            by_a_person(first_a_person, "not_delivered"),
        ]
    );
    f.cleanup().await
}
