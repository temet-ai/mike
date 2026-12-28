use serde_json::{Value, json};

use super::Supply;
use crate::lesson_cache::UseRecord;
use crate::lesson_receipts::candidates::tests::{hold, read_as};
use crate::lesson_use::test_data::supply;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

const TURN: usize = 4;
const RECORDED: &str = "ship the tide table";
const DELIVERED: &str = "Another Claude session sent a message:\nship the tide table with scripts/cx\n\nSay when it is out.";
const LESSON: &str = "Before deploying, read the log.";

fn delivered(asked_request: Option<&str>) -> Supply {
    Supply {
        prompt: Some(DELIVERED.to_owned()),
        asked_request: asked_request.map(str::to_owned),
        ..supply(1, 1, 1, 0)
    }
}

#[test]
fn inputs_rebuilt_from_a_recorded_request_keep_the_first_paragraph_of_a_delivered_message() {
    let rebuilt = |asked| delivered(asked).inputs_rebuilt(UseRecord::default(), None);
    let cleaned = rebuilt(None);
    assert!(cleaned.names_match.abs() < 1e-9 && cleaned.words_match.abs() < 1e-9);
    let recorded = rebuilt(Some(
        "ship the tide table with scripts/cx\n\nSay when it is out.",
    ));
    assert!((recorded.names_match - 1.0).abs() < 1e-9);
    assert!((recorded.words_match - 0.25).abs() < 1e-9);
}

#[test]
fn inputs_rebuilt_from_a_typed_prompt_are_the_same_with_its_record_and_keep_the_earlier_turn() {
    let typed = Supply {
        earlier_ask: Some("check every build".to_owned()),
        earlier_answer: Some("All green.".to_owned()),
        ..supply(1, 1, 1, 0)
    };
    let recorded = Supply {
        asked_request: typed.prompt.clone(),
        ..typed.clone()
    };
    let inputs = |one: &Supply| one.inputs_rebuilt(UseRecord::default(), None);
    assert_eq!(inputs(&typed), inputs(&recorded));
    assert!((inputs(&recorded).words_match - 0.75).abs() < 1e-9);
}

#[test]
fn request_is_lost_only_when_a_dropped_paragraph_opens_the_prompt() {
    let is_lost = |prompt: &str| {
        let prompt = Some(prompt.to_owned());
        Supply {
            prompt,
            ..supply(1, 1, 1, 0)
        }
        .request_is_lost()
    };
    assert!(is_lost(DELIVERED));
    assert!(is_lost("The tether plugin sent a message:\nship it"));
    assert!(is_lost(
        "<system-reminder>a note</system-reminder>\n<channel source=\"mail\">\nship it"
    ));
    assert!(!is_lost("ship the tide table\n\nSay when it is out."));
    assert!(!is_lost("ship it\n\nMail from another boat:\nwait"));
    assert!(!is_lost("<system-reminder>a note</system-reminder>"));
    assert!(!is_lost(""));
}

fn from_its_record(action: &str) -> Value {
    json!({"past": true, "linked": false, "revision": "", "numbers": false, "action": action})
}

async fn with_delivered_prompt() -> anyhow::Result<SituationFixture> {
    let f = SituationFixture::isolated().await?;
    sqlx::query(
        "UPDATE requests.requests r SET operator_turn_id = t.id
           FROM memory.operator_turns t WHERE t.start_request_id = r.id",
    )
    .execute(f.handle.pool())
    .await?;
    prompt_of_the_turn(&f, DELIVERED).await?;
    Ok(f)
}

async fn prompt_of_the_turn(f: &SituationFixture, prompt: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.operator_turns SET user_prompt = $2 WHERE start_request_id = $1")
        .bind(f.requests[TURN])
        .bind(prompt)
        .execute(f.handle.pool())
        .await?;
    Ok(())
}

async fn name_the_request(f: &SituationFixture, item: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.past_lesson_requests (opportunity_id, request_id, checked_at)
         SELECT opportunity_id, $2, now() FROM decisions.items WHERE id = $1",
    )
    .bind(item)
    .bind(f.requests[TURN])
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn snapshot(
    f: &SituationFixture,
    item: i64,
    (cut, is_withdrawn): (&[&str], bool),
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE decisions.snapshots s
            SET cut = $2, text_withdrawn_at = CASE WHEN $3 THEN now() END
           FROM decisions.items i WHERE i.id = $1 AND s.opportunity_id = i.opportunity_id",
    )
    .bind(item)
    .bind(cut)
    .bind(is_withdrawn)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn asked_request(f: &SituationFixture, lesson: i64) -> anyhow::Result<Option<String>> {
    let supplies = f.rebuilt().await?.supplies;
    let case = supplies.into_iter().find(|one| one.lesson_id == lesson);
    case.map(|one| one.asked_request)
        .ok_or_else(|| anyhow::anyhow!("the case itself must stay"))
}

#[tokio::test]
async fn the_request_of_a_lesson_kept_back_is_read_from_its_decision_only_while_it_is_whole()
-> anyhow::Result<()> {
    let f = with_delivered_prompt().await?;
    let (item, lesson) = hold(
        &f.handle,
        f.requests[TURN],
        (LESSON, from_its_record("held")),
    )
    .await?;
    name_the_request(&f, item).await?;
    read_as(&f.handle, item, (false, true)).await?;
    assert_eq!(asked_request(&f, lesson).await?.as_deref(), Some(RECORDED));

    snapshot(&f, item, (&["task"], false)).await?;
    assert_eq!(asked_request(&f, lesson).await?, None, "it was cut");
    snapshot(&f, item, (&[], true)).await?;
    assert_eq!(asked_request(&f, lesson).await?, None, "it was withdrawn");
    snapshot(&f, item, (&[], false)).await?;
    assert_eq!(asked_request(&f, lesson).await?.as_deref(), Some(RECORDED));

    prompt_of_the_turn(&f, "mend the other boat").await?;
    assert_eq!(
        asked_request(&f, lesson).await?,
        None,
        "the turn has other words"
    );
    f.db.cleanup().await
}

#[tokio::test]
async fn the_request_of_an_older_supply_needs_exactly_one_decision_that_names_it()
-> anyhow::Result<()> {
    let f = with_delivered_prompt().await?;
    let sent = || from_its_record("sent");
    let (item, lesson) = hold(&f.handle, f.requests[TURN], (LESSON, sent())).await?;
    let supplied = f.received(lesson, TURN, "used").await?;
    sqlx::query("UPDATE memory.supplied_items SET supplied_at = clock_timestamp() WHERE id = $1")
        .bind(supplied)
        .execute(f.handle.pool())
        .await?;
    assert_eq!(
        asked_request(&f, lesson).await?,
        None,
        "no decision names it"
    );
    name_the_request(&f, item).await?;
    assert_eq!(asked_request(&f, lesson).await?.as_deref(), Some(RECORDED));

    let (second, _) = hold(&f.handle, f.requests[TURN], ("Another lesson.", sent())).await?;
    sqlx::query(
        "WITH same AS (
             UPDATE decisions.items SET question_key = 'lesson_' || $2::bigint WHERE id = $1
             RETURNING opportunity_id)
         UPDATE decisions.records r
            SET state = jsonb_set(r.state, ARRAY['lessons', $2::bigint::text],
                                  jsonb_build_object('kind', 'correction', 'text', $3::text))
           FROM same JOIN decisions.attempts a ON a.opportunity_id = same.opportunity_id
          WHERE r.id = a.record_id",
    )
    .bind(second)
    .bind(lesson)
    .bind(LESSON)
    .execute(f.handle.pool())
    .await?;
    name_the_request(&f, second).await?;
    assert_eq!(
        asked_request(&f, lesson).await?,
        None,
        "two decisions sent it"
    );
    f.db.cleanup().await
}
