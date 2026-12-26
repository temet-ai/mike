use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::compose::compose;
use super::questions::{key, questions};
use super::state::{Candidate, Reason, state};
use super::{ObservedWork, POINT, QUESTION_SET, VERDICTS, Verdicts, fill, pending, remember};
use crate::llm::decisions::Answer;
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::remembered::Answerer;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn candidate(session_id: i64, prompt: &str, reason: Reason) -> Candidate {
    Candidate {
        session_id,
        first_prompt: prompt.to_owned(),
        project_path: Some("/work/app".to_owned()),
        folder: Some("/work/app/src".to_owned()),
        origin: "direct",
        turn_count: 1,
        reason,
        work: ObservedWork::default(),
    }
}

fn answered(pairs: &[(i64, f64)]) -> Asked {
    Asked::answered(
        pairs
            .iter()
            .map(|(id, p)| {
                (
                    key(*id),
                    Answer::Noul {
                        noul: *p,
                        confidence: None,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>(),
    )
}

#[test]
fn questions_ask_one_noul_per_candidate_session() {
    let a = candidate(1, "Reply with exactly OK", Reason::RegexMatch);
    let b = candidate(2, "hi", Reason::ShortSingleTurn);
    let asked = questions(&[&a, &b]);
    assert_eq!(asked.len(), 2);
    assert!(asked.contains_key(&key(1)));
    assert!(asked.contains_key(&key(2)));
}

#[test]
fn state_carries_the_prompt_and_whether_the_pattern_matched() {
    let a = candidate(1, "Reply with exactly OK", Reason::RegexMatch);
    let value = state(&[&a]);
    assert_eq!(
        value["sessions"][key(1)]["probe_pattern_matched"],
        serde_json::json!(true)
    );
    assert_eq!(
        value["sessions"][key(1)]["first_prompt"],
        serde_json::json!("Reply with exactly OK")
    );
}

#[test]
fn compose_marks_a_session_a_probe_at_or_above_one_half() {
    let a = candidate(1, "x", Reason::RegexMatch);
    let b = candidate(2, "y", Reason::RegexMatch);
    let found = compose(&answered(&[(1, 0.9), (2, 0.2)]), &[&a, &b]);
    assert_eq!(found.len(), 2);
    assert!(found[0].is_probe);
    assert!(!found[1].is_probe);
    assert!((found[1].score() - 0.8).abs() < 1e-9);
}

#[test]
fn compose_failed_call_gives_no_verdicts() {
    let a = candidate(1, "x", Reason::RegexMatch);
    assert!(compose(&Asked::failed_with("timeout"), &[&a]).is_empty());
}

#[test]
fn remember_then_verdict_returns_the_answer_and_pending_skips_known_sessions() {
    let id = 987_654_001;
    let by = Answerer::for_tests("m");
    let found = super::Verdict {
        session_id: id,
        is_probe: true,
        probability: 0.9,
    };
    remember(&by, &[found]);
    let open = |by: &Answerer| {
        let candidates = [(id, "x"), (id + 1, "y")];
        let candidates = candidates.map(|(id, text)| candidate(id, text, Reason::RegexMatch));
        let left = pending(by, candidates.into());
        left.iter().map(|c| c.session_id).collect::<Vec<_>>()
    };
    assert_eq!(open(&by), [id + 1]);
    assert_eq!(Verdicts::Of(by).on(id), Some(true));
    let fitted = Answerer::for_tests("m+fit");
    assert_eq!(open(&fitted), [id, id + 1], "a fitted model is asked again");
    assert_eq!(Verdicts::Of(fitted).on(id), None);
    assert_eq!(Verdicts::Off.on(id), None);
}

#[test]
fn pending_skips_a_session_the_facts_settle() {
    let mut committed = candidate(987_654_011, "continue", Reason::ShortSingleTurn);
    committed.work.commits = 1;
    let mut drill = candidate(987_654_012, "hi", Reason::ShortSingleTurn);
    drill.work.declared = Some("let-through-check".to_owned());
    let by = Answerer::for_tests("m");
    assert!(pending(&by, vec![committed, drill]).is_empty());
}

#[test]
fn state_carries_the_origin_the_folder_and_the_work_so_far() {
    let mut a = candidate(1, "rename a to first", Reason::ShortSingleTurn);
    a.origin = "mike_launch";
    a.turn_count = 2;
    a.work.tool_calls = 7;
    let value = state(&[&a]);
    assert_eq!(value["sessions"][key(1)]["folder"], json!("/work/app/src"));
    assert_eq!(value["sessions"][key(1)]["tool_calls"], json!(7));
    assert_eq!(value["sessions"][key(1)]["origin"], json!("mike_launch"));
    assert_eq!(value["sessions"][key(1)]["turn_count"], json!(2));
}

#[test]
fn questions_name_scripted_test_tasks_as_probes() {
    let a = candidate(1, "rename a to first", Reason::ShortSingleTurn);
    let text = serde_json::to_string(&questions(&[&a])).unwrap_or_default();
    assert!(text.contains("scripted"));
}

#[tokio::test]
async fn fill_asks_once_and_reuses_the_stored_answers_in_a_fresh_process() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let id = 987_654_101;
    sqlx::query(
        "INSERT INTO sessions.sessions (id, session_uuid, project_id, first_seen, last_seen)
         OVERRIDING SYSTEM VALUE VALUES ($1, $2, $3, now(), now())",
    )
    .bind(id)
    .bind(uuid::Uuid::new_v4())
    .bind(persist.sentinel_project_id().await?)
    .execute(persist.pool())
    .await?;
    let server = MockServer::start().await;
    let reply = json!({
        "model": "small-1",
        "answers": { key(id): {"type": "noul", "noul": 0.9} },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    });
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(reply))
        .mount(&server)
        .await;
    let env = DecisionEnv::new(
        persist.clone(),
        true,
        Arc::new(typed_stub::overlay(&server.uri())),
    );
    for _ in 0..2 {
        VERDICTS.forget(&id);
        fill(
            &env,
            vec![candidate(id, "rename a to first", Reason::ShortSingleTurn)],
        )
        .await;
        assert_eq!(Verdicts::LastGiven.on(id), Some(true));
    }
    let calls = server.received_requests().await.map_or(0, |r| r.len());
    assert_eq!(calls, 1);
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.records WHERE point = $1 AND question_set = $2",
    )
    .bind(POINT)
    .bind(QUESTION_SET)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(stored, 1);
    persist.pool().close().await;
    db.cleanup().await
}
