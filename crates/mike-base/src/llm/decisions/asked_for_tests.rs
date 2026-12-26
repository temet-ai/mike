use std::time::{Duration, Instant};

use uuid::Uuid;

use super::{
    AskedFor, Ledger, OPEN_FOR, Prompt, after_tool, asked, now, opened, prompt_captured,
    request_captured, result_of, results_captured, whole_lines, within, write,
};
use crate::llm::decisions::ours::local::in_prompt;
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

const WRAPPED: &str = "Another session sent a message:\n<message from=\"a\">\nPlease run the checks on the branch and tell me what fails.\n</message>";
const ASKED: &str = "Please run the checks on the branch and tell me what fails.";

fn asks(ledger: &mut Ledger, session: &str, text: &str, at: Instant) -> (AskedFor, Uuid) {
    let (key, attempt) = (AskedFor::Prompt(Uuid::new_v4()), Uuid::new_v4());
    ledger.open(key, at).prompt = Some(Prompt {
        session: session.to_owned(),
        text: whole_lines(text),
    });
    ledger.asked(key, attempt, at);
    (key, attempt)
}

fn carried(ledger: &mut Ledger, session: &str, text: &str) -> Vec<AskedFor> {
    ledger.prompts_in(session, &[whole_lines(text)])
}

#[test]
fn attempts_of_a_request_get_the_id_it_was_captured_under_and_not_its_number() {
    let mut ledger = Ledger::default();
    let at = Instant::now();
    let (pipeline, capture) = (RequestId::from_raw(12), RequestId::from_raw(1_340_245));
    let key = AskedFor::Request(pipeline);
    let (early, late) = (Uuid::new_v4(), Uuid::new_v4());
    assert_eq!(ledger.asked(key, early, at), None);
    assert_eq!(ledger.captured(key, capture, at), [early]);
    assert_eq!(ledger.asked(key, late, at), Some(capture), "answered later");
    assert!(ledger.captured(key, RequestId::from_raw(9), at).is_empty());
}

#[test]
fn a_prompt_is_found_by_its_whole_text_in_its_own_session() {
    let mut ledger = Ledger::default();
    let at = Instant::now();
    let (key, attempt) = asks(&mut ledger, "one", ASKED, at);
    assert!(carried(&mut ledger, "two", ASKED).is_empty());
    assert!(carried(&mut ledger, "one", "Please run the checks").is_empty());
    assert_eq!(carried(&mut ledger, "one", WRAPPED), [key]);
    assert_eq!(ledger.captured(key, RequestId::from_raw(7), at), [attempt]);
    assert!(carried(&mut ledger, "one", WRAPPED).is_empty(), "once");
}

#[test]
fn a_prompt_asked_about_twice_belongs_to_no_request() {
    let mut ledger = Ledger::default();
    let at = Instant::now();
    asks(&mut ledger, "one", "continue", at);
    asks(&mut ledger, "one", "continue", at);
    assert!(carried(&mut ledger, "one", "continue").is_empty());
    let (key, _) = asks(&mut ledger, "one", "continue", at);
    assert_eq!(
        carried(&mut ledger, "one", "continue"),
        [key],
        "the two before it no longer count"
    );
}

#[test]
fn a_short_prompt_is_not_found_inside_a_longer_one() {
    let mut ledger = Ledger::default();
    let at = Instant::now();
    asks(&mut ledger, "one", "yes", at);
    assert!(carried(&mut ledger, "one", "The answers are:\nyes\nno").is_empty());
    let (longer, _) = asks(&mut ledger, "one", WRAPPED, at);
    asks(&mut ledger, "one", ASKED, at);
    assert_eq!(carried(&mut ledger, "one", WRAPPED), [longer]);
}

#[test]
fn two_messages_that_arrive_in_one_request_both_belong_to_it() {
    let mut ledger = Ledger::default();
    let at = Instant::now();
    let other = "The migration now adds a column, so please read it again.";
    let (first, _) = asks(&mut ledger, "one", ASKED, at);
    let (second, _) = asks(&mut ledger, "one", other, at);
    let found = carried(&mut ledger, "one", &format!("{ASKED}\n\n{other}"));
    assert_eq!(found.len(), 2);
    assert!(found.contains(&first) && found.contains(&second));
}

#[test]
fn a_prompt_that_was_never_sent_is_forgotten() {
    let mut ledger = Ledger::default();
    let at = Instant::now();
    asks(&mut ledger, "one", ASKED, at);
    let later = at + OPEN_FOR + Duration::from_secs(1);
    ledger.open(AskedFor::Request(RequestId::from_raw(1)), later);
    assert!(carried(&mut ledger, "one", ASKED).is_empty());
}

#[test]
fn a_step_is_found_by_the_result_of_its_own_tool_call_in_its_own_session() {
    let mut ledger = Ledger::default();
    let (at, attempt) = (Instant::now(), Uuid::new_v4());
    let key = result_of("one", "toolu_a");
    ledger.open(key, at).tool_use = Some("toolu_a".to_owned());
    ledger.asked(key, attempt, at);
    assert!(ledger.results_in("two", &["toolu_a"]).is_empty());
    assert!(ledger.results_in("one", &["toolu_b"]).is_empty());
    assert_eq!(ledger.results_in("one", &["toolu_b", "toolu_a"]), [key]);
    assert_eq!(ledger.captured(key, RequestId::from_raw(7), at), [attempt]);
    let resent = ledger.results_in("one", &["toolu_a"]);
    assert!(
        resent.is_empty(),
        "the history is sent again with a later request"
    );
}

#[test]
fn a_step_without_the_id_of_its_tool_call_belongs_to_no_request() {
    let long = "t".repeat(129);
    for id in [None, Some(""), Some("two words"), Some(long.as_str())] {
        assert_eq!(after_tool("one", id), AskedFor::Nothing, "{id:?}");
    }
}

#[tokio::test]
async fn now_names_the_request_before_the_prompt_call() {
    assert_eq!(now(), AskedFor::Nothing);
    let call = Uuid::new_v4();
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    let row = AskedFor::Request(RequestId::from_raw(42));
    assert_eq!(
        in_prompt(call, end, async { now() }).await,
        AskedFor::Prompt(call)
    );
    let inside = within(row, in_prompt(call, end, async { now() })).await;
    assert_eq!(inside, row);
}

async fn stored_requests(persist: &PersistHandle, session: Uuid) -> anyhow::Result<Vec<i64>> {
    let project = seed_project(persist.pool(), &format!("asked-for-{session}")).await?;
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(session)
    .bind(project)
    .execute(persist.pool())
    .await?;
    seed_session_turns(persist.pool(), &session.to_string(), project, 2).await?;
    let mut rows: Vec<i64> = sqlx::query_scalar(
        "UPDATE requests.requests r
            SET human_prompt = 'continue',
                request_headers = jsonb_build_array(
                    jsonb_build_array('x-claude-code-prompt-id', $1::text))
           FROM sessions.sessions s WHERE s.id = r.session_id AND s.session_uuid = $1
         RETURNING r.id",
    )
    .bind(session)
    .fetch_all(persist.pool())
    .await?;
    rows.sort_unstable();
    Ok(rows)
}

async fn linked(persist: &PersistHandle, attempt: Uuid) -> anyhow::Result<Option<(i64, String)>> {
    Ok(sqlx::query_as(
        "SELECT request_id, how FROM decisions.attempt_requests WHERE attempt_id = $1",
    )
    .bind(attempt)
    .fetch_optional(persist.pool())
    .await?)
}

#[tokio::test]
async fn a_decision_is_stored_with_the_row_of_its_request_and_never_with_the_process_number()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let session = Uuid::new_v4();
    let rows = stored_requests(&persist, session).await?;
    let capture = RequestId::from_raw(rows[0].unsigned_abs());
    let pipeline = RequestId::from_raw(rows[1].unsigned_abs());
    let (while_shaped, late, by_prompt) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let ask = |attempt| {
        let persist = persist.clone();
        async move { asked(&persist, Some(attempt)) }
    };

    persist.hold_request_row(capture);
    within(AskedFor::Request(pipeline), ask(while_shaped)).await;
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    in_prompt(Uuid::new_v4(), end, async {
        opened(&session.to_string(), "continue");
        ask(by_prompt).await;
    })
    .await;
    let (session_id, tool) = (session.to_string(), format!("toolu_{session}"));
    let after_a_step = Uuid::new_v4();
    let step = after_tool(&session_id, Some(&tool));
    in_prompt(Uuid::new_v4(), end, within(step, ask(after_a_step))).await;
    request_captured(&persist, pipeline, capture);
    results_captured(&persist, &session_id, &["toolu_other", &tool], capture);
    prompt_captured(&persist, &session.to_string(), &["continue"], capture);
    within(AskedFor::Request(pipeline), ask(late)).await;
    assert_eq!(linked(&persist, while_shaped).await?, None, "no row yet");

    persist.request_row_written(capture, rows[0]).await;
    let at = |how: &str| Some((rows[0], how.to_owned()));
    assert_eq!(linked(&persist, while_shaped).await?, at("request"));
    assert_eq!(linked(&persist, late).await?, at("request"));
    assert_eq!(linked(&persist, by_prompt).await?, at("prompt"));
    assert_eq!(linked(&persist, after_a_step).await?, at("tool_result"));
    Ok(())
}

#[tokio::test]
async fn write_links_to_the_stored_request_and_leaves_a_retry_out() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let rows = stored_requests(&persist, Uuid::new_v4()).await?;
    let (first, retry) = (rows[0], rows[1]);
    let (one, other) = (Uuid::new_v4(), Uuid::new_v4());

    assert_eq!(write(&persist, &[one], (first, "prompt"), None).await?, 1);
    assert_eq!(write(&persist, &[one], (retry, "request"), None).await?, 0);
    assert_eq!(write(&persist, &[other], (retry, "prompt"), None).await?, 0);
    assert_eq!(write(&persist, &[other], (-1, "request"), None).await?, 0);
    assert_eq!(
        linked(&persist, one).await?,
        Some((first, "prompt".to_owned()))
    );
    assert_eq!(linked(&persist, other).await?, None);

    let tool = format!("toolu_{}", Uuid::new_v4());
    sqlx::query(
        "WITH called AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id)
             SELECT $2, id, 0, 'Edit', '{}', session_id FROM requests.requests WHERE id = $1
             RETURNING id, session_id)
         INSERT INTO tools.results
                (request_id, tool_use_id, ord, is_error, content, content_sha256, content_bytes, session_id)
         SELECT $1, id, 0, false, '{}', md5('') || md5(''), 0, session_id FROM called",
    )
    .bind(first)
    .bind(&tool)
    .execute(persist.pool())
    .await?;
    let (late, step) = (Uuid::new_v4(), Uuid::new_v4());
    let result_in = |request| (request, "tool_result");
    let of_that_call = Some(tool.as_str());
    let sent_again = write(&persist, &[late], result_in(retry), of_that_call).await?;
    assert_eq!(sent_again, 0, "an earlier request already had this result");
    assert_eq!(write(&persist, &[late], result_in(first), None).await?, 0);
    assert_eq!(
        write(&persist, &[step], result_in(first), of_that_call).await?,
        1
    );
    Ok(())
}
