use serde_json::{Value, json};

use super::super::selection::selection_tests::row;
use crate::lesson_use::in_time::MachineTimes;
use crate::lesson_use::standing::Retired;
use crate::store::persistence::lesson_fits::{ACTIVATED, CANDIDATE};
use crate::store::persistence::lessons::selection::TakenBackBy;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

#[tokio::test]
async fn a_fit_cannot_be_stored_as_in_force_and_a_candidate_decides_nothing() -> anyhow::Result<()>
{
    let f = SituationFixture::isolated().await?;
    let lessons = || f.handle.lessons();
    let direct = lessons().store_selection_fit(&row(ACTIVATED, None)?).await;
    assert!(direct.is_err(), "it skipped its trial");
    let fit = lessons()
        .store_selection_fit(&row(CANDIDATE, None)?)
        .await?;
    assert_eq!(lessons().selection_in_force().await?, None);
    let tried = lessons().selection_on_trial().await?;
    assert_eq!(tried.map(|tried| tried.fit_id), Some(fit));
    let newest = lessons().newest_selection_fit().await?;
    assert!(newest.is_some_and(|newest| newest.on_trial));

    let how = ("it held", &json!({"timing": []}));
    assert!(lessons().put_in_force(fit, how).await?);
    assert!(!lessons().put_in_force(fit, how).await?, "only once");
    let running = lessons().selection_in_force().await?;
    assert_eq!(running.map(|running| running.fit_id), Some(fit));
    assert_eq!(lessons().selection_on_trial().await?, None);
    f.db.cleanup().await
}

#[tokio::test]
async fn a_candidate_that_was_taken_back_cannot_come_in_force() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lessons = || f.handle.lessons();
    let fit = lessons()
        .store_selection_fit(&row(CANDIDATE, None)?)
        .await?;
    let out = [Retired {
        fit_id: fit,
        why: "by hand".to_owned(),
    }];
    let by = TakenBackBy::Operator;
    assert!(lessons().take_back_selection_fits(&out, by).await?);
    assert_eq!(lessons().selection_on_trial().await?, None);
    assert!(!lessons().put_in_force(fit, ("", &json!({}))).await?);
    assert_eq!(lessons().selection_in_force().await?, None);
    f.db.cleanup().await
}

const PROMPTS: &str = "INSERT INTO decisions.lesson_prompt_timings
        (request_id, observed_at, session_uuid, client, at_step, server_outcome, server_us, budget_ms,
         client_host, received_at, client_outcome, elapsed_ms, prompt_ms, fit_tried, fit_us, fit_settles)
 SELECT gen_random_uuid(), now() - interval '1 hour', md5((n % 3)::text)::uuid, c.client, c.at_step,
        c.server, CASE WHEN c.server IS NOT NULL THEN 300000 END, 500, 'desk',
        CASE WHEN c.told IS NOT NULL THEN now() END, c.told, c.ms, c.ms,
        CASE WHEN c.tried THEN 7 END, CASE WHEN c.tried THEN 100 + n END,
        CASE WHEN c.tried THEN c.settles END
   FROM jsonb_to_recordset($1) AS c(times integer, client text, at_step boolean, server text,
                                    told text, ms integer, tried boolean, settles boolean)
  CROSS JOIN LATERAL generate_series(1, c.times) n";

fn prompts(times: i32, server: Option<&str>, told: Option<(&str, i32)>, tried: bool) -> Value {
    json!({
        "times": times, "client": "tether", "at_step": false, "server": server,
        "told": told.map(|(outcome, _)| outcome), "ms": told.map(|(_, ms)| ms),
        "tried": tried, "settles": tried,
    })
}

async fn given(f: &SituationFixture, calls: Value) -> anyhow::Result<()> {
    let calls = sqlx::query(PROMPTS).bind(calls);
    calls.execute(f.handle.pool()).await?;
    Ok(())
}

#[tokio::test]
async fn the_times_of_a_fit_are_what_the_client_had_and_every_missing_one_shows()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let mut step = prompts(9, Some("ok"), Some(("ok", 90)), true);
    step["at_step"] = json!(true);
    let mut by_proxy = prompts(9, Some("ok"), None, true);
    by_proxy["client"] = json!("proxy");
    let calls = json!([
        prompts(20, Some("ok"), Some(("ok", 400)), true),
        prompts(4, Some("ok"), None, true),
        prompts(3, Some("ok"), Some(("late", 700)), true),
        prompts(5, Some("deadline"), Some(("timeout", 640)), false),
        prompts(2, None, Some(("transport", 30)), false),
        prompts(6, Some("ok"), Some(("ok", 200)), false),
        step,
        by_proxy,
    ]);
    given(&f, calls).await?;
    let times = |now| {
        let lessons = f.handle.lessons();
        lessons.fit_times(7, (chrono::DateTime::UNIX_EPOCH, now))
    };
    let now = f.database_now().await?;
    let expected = MachineTimes {
        machine: "desk".to_owned(),
        prompts: 40,
        tried: 27,
        cost_p95_us: Some(119),
        newest: 34,
        sessions: 3,
        in_time: 20,
        late: 10,
        not_told: 4,
        without_trace: 2,
        cut_off: 5,
        told_p95_ms: Some(700),
        projected_no_question: 27,
        projected_no_question_when_late: 7,
    };
    assert_eq!(times(now).await?, [expected]);
    let too_early = now - chrono::Duration::hours(1);
    assert!(times(too_early).await?.is_empty(), "clients report late");
    f.db.cleanup().await
}

#[tokio::test]
async fn only_the_newest_hundred_prompts_of_a_machine_are_held_to_the_target() -> anyhow::Result<()>
{
    let f = SituationFixture::isolated().await?;
    given(&f, json!([prompts(100, Some("deadline"), None, true)])).await?;
    sqlx::query(
        "UPDATE decisions.lesson_prompt_timings SET observed_at = observed_at - interval '1 day'",
    )
    .execute(f.handle.pool())
    .await?;
    given(
        &f,
        json!([prompts(97, Some("ok"), Some(("ok", 300)), true)]),
    )
    .await?;
    let now = f.database_now().await?;
    let since = chrono::DateTime::UNIX_EPOCH;
    let times = f.handle.lessons().fit_times(7, (since, now)).await?;
    let counted: Vec<_> = times
        .iter()
        .map(|one| (one.prompts, one.newest, one.in_time, one.not_told))
        .collect();
    assert_eq!(counted, [(197, 100, 97, 3)]);
    f.db.cleanup().await
}
