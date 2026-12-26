use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{Duration as Span, Utc};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::Answer;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::trace::settled;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

fn project(path: &str, name: &str, remote: Option<&str>, age_days: i64) -> MergeCandidate {
    MergeCandidate {
        id: 1,
        project_uuid: Uuid::new_v4(),
        project_path: path.to_owned(),
        display_name: name.to_owned(),
        last_seen: Utc::now() - Span::days(age_days),
        origin_urls: remote.map(|r| vec![r.to_owned()]).unwrap_or_default(),
    }
}

fn answered(p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        SAME.to_owned(),
        Answer::Noul {
            noul: p,
            confidence: None,
        },
    )]))
}

fn reply(p: f64) -> Value {
    json!({
        "model": "small-1",
        "answers": {SAME: {"type": "noul", "noul": p}},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

async fn stub(status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn decider(server: &MockServer, persist: &PersistHandle) -> Decider {
    Decider::with_mode(
        persist,
        &typed_stub::overlay(&server.uri()),
        POINT,
        DecisionMode::On,
    )
}

fn keys_of(candidates: &[MergeCandidate]) -> Vec<String> {
    pairs(candidates, &HashSet::new())
        .iter()
        .map(Pair::key)
        .collect()
}

async fn listed(decider: &Decider, candidates: &[MergeCandidate]) -> anyhow::Result<Vec<Offer>> {
    sqlx::query(
        "INSERT INTO projects.pair_samples (pair_key, chance, is_held)
         SELECT unnest($1::text[]), 0.2, false ON CONFLICT DO NOTHING",
    )
    .bind(keys_of(candidates))
    .execute(decider.persist().pool())
    .await?;
    let found = suggest(decider, candidates, &HashSet::new()).await?;
    assert_eq!(found.held_back, 0);
    Ok(found.offers)
}

#[test]
fn pairs_name_the_older_project_as_the_source() {
    let newer = project("/src/app", "app", None, 0);
    let older = project("/src/app-wt-1", "app-wt-1", None, 5);
    let candidates = [older.clone(), newer.clone()];
    let found = pairs(&candidates, &HashSet::new());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source.project_path, "/src/app-wt-1");
    assert_eq!(found[0].target.project_path, "/src/app");
}

#[test]
fn pairs_put_the_likeliest_first_and_leave_out_two_a_person_called_different() {
    let app = project("/src/app", "app", None, 0);
    let copy = project("/old/app", "app", None, 2);
    let tree = project("/src/app/.claude/worktrees/fix", "fix", None, 0);
    let candidates = [copy.clone(), tree.clone(), app.clone()];
    let named = |found: Vec<Pair<'_>>| -> Vec<(String, String)> {
        found
            .iter()
            .map(|pair| {
                (
                    pair.source.project_path.clone(),
                    pair.target.project_path.clone(),
                )
            })
            .collect()
    };
    let folder = (tree.project_path.clone(), app.project_path.clone());
    let duplicate = (copy.project_path.clone(), app.project_path.clone());
    let all = named(pairs(&candidates, &HashSet::new()));
    assert_eq!(all, [folder.clone(), duplicate]);
    let differ = HashSet::from([rules::pair_key(copy.project_uuid, app.project_uuid)]);
    assert_eq!(named(pairs(&candidates, &differ)), [folder]);
}

#[test]
fn compose_an_answered_noul_gives_the_probability_and_a_failed_call_nothing() {
    assert_eq!(compose(&answered(0.8)), Some(0.8));
    assert_eq!(compose(&Asked::failed_with("timeout")), None);
}

#[tokio::test]
async fn suggest_on_a_high_answer_proposes_the_merge_without_making_it() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(0.9)).await;
    let decider = decider(&server, &persist);
    let candidates = [
        project("/src/billing", "billing", None, 0),
        project("/src/billing-wt-1", "billing-wt-1", None, 4),
    ];
    let found = listed(&decider, &candidates).await?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].suggestion.source_path, "/src/billing-wt-1");
    assert_eq!(found[0].suggestion.target_path, "/src/billing");
    settled(&persist).await;
    assert_eq!(
        what_became_of(&persist).await?,
        (false, vec!["intended".to_owned()])
    );

    offers::keep(&persist, &found).await?;
    assert_eq!(offers::confirm_offered(&persist).await?, 1);
    assert_eq!(
        what_became_of(&persist).await?,
        (true, vec!["delivered".to_owned()])
    );

    remembered().clear();
    let after_a_restart = listed(&decider, &candidates).await?;
    assert_eq!(after_a_restart.len(), 1);
    assert_ne!(after_a_restart[0].attempt_id, found[0].attempt_id);
    let asked = server.received_requests().await.map(|all| all.len());
    assert_eq!(
        asked,
        Some(1),
        "the answer of before the restart is used again"
    );
    settled(&persist).await;
    let both = vec!["delivered".to_owned(), "intended".to_owned()];
    assert_eq!(what_became_of(&persist).await?, (true, both));
    offers::keep(&persist, &after_a_restart).await?;
    assert_eq!(offers::confirm_offered(&persist).await?, 1);
    assert_eq!(offers::confirm_offered(&persist).await?, 0);
    persist.pool().close().await;
    db.cleanup().await
}

async fn what_became_of(persist: &PersistHandle) -> anyhow::Result<(bool, Vec<String>)> {
    let shown: Option<bool> = sqlx::query_scalar(
        "SELECT bool_and(decisions.answer_was_shown(i.id, now())) FROM decisions.items i",
    )
    .fetch_one(persist.pool())
    .await?;
    let effects: Vec<String> =
        sqlx::query_scalar("SELECT status FROM decisions.effects ORDER BY status")
            .fetch_all(persist.pool())
            .await?;
    Ok((shown.unwrap_or(false), effects))
}

#[tokio::test]
async fn suggest_with_a_failing_client_proposes_nothing() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(500, json!({})).await;
    let decider = decider(&server, &persist);
    let candidates = [
        project("/src/ledger", "ledger", None, 0),
        project("/src/ledger-wt-1", "ledger-wt-1", None, 4),
    ];
    assert!(listed(&decider, &candidates).await?.is_empty());
    persist.pool().close().await;
    db.cleanup().await
}

fn reply_after_three_seconds(
    finished: &Arc<AtomicUsize>,
) -> impl Future<Output = Reply> + Send + 'static {
    let finished = Arc::clone(finished);
    async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        finished.fetch_add(1, Ordering::SeqCst);
        Reply {
            probability: Some(0.9),
            next_would_fail: false,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn replies_until_the_limit_with_three_seconds_a_question_gives_what_came_in_time() {
    let started = tokio::time::Instant::now();
    let finished = Arc::new(AtomicUsize::new(0));
    let pairs: Vec<usize> = (0..MAX_ASKS_PER_READ).collect();

    let replies = replies_until(started + ASK_FOR, pairs, |_| {
        reply_after_three_seconds(&finished)
    })
    .await;

    assert_eq!(replies, [(0, 0.9), (1, 0.9), (2, 0.9)]);
    assert_eq!(started.elapsed(), ASK_FOR);
    assert!(ASK_FOR * 2 < crate::api::manifest::INSPECT_TIMEOUT);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        finished.load(Ordering::SeqCst),
        4,
        "the question asked when the time ran out is still answered, and no other is asked"
    );
}

#[tokio::test]
async fn replies_until_a_refused_question_goes_on_and_a_lost_model_ends_it() {
    let until = tokio::time::Instant::now() + ASK_FOR;
    let replies = replies_until(until, vec![0, 1, 2, 3], |pair: &usize| {
        let pair = *pair;
        async move {
            Reply {
                probability: (pair == 1).then_some(0.8),
                next_would_fail: pair == 2,
            }
        }
    })
    .await;
    assert_eq!(replies, [(1, 0.8)]);
}

#[tokio::test]
async fn suggest_a_worktree_folder_is_settled_by_code_and_says_why() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(0.1)).await;
    let decider = decider(&server, &persist);
    let candidates = [
        project("/src/parser", "parser", None, 4),
        project("/src/parser/.claude/worktrees/fix", "fix", None, 0),
    ];
    let found = listed(&decider, &candidates).await?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].suggestion.target_path, "/src/parser");
    assert!(found[0].suggestion.because.is_some());
    assert!(
        found[0]
            .version
            .ends_with("project_pair_v1/worktree_folder")
    );
    assert!(found[0].attempt_id.is_some());
    let asked = server.received_requests().await.map(|all| all.len());
    assert_eq!(asked, Some(0));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn a_held_pair_is_asked_about_and_stays_off_the_list_until_somebody_wants_to_see_it()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(0.9)).await;
    let decider = decider(&server, &persist);
    let candidates = [
        project("/src/invoices", "invoices", None, 0),
        project("/src/invoices-wt-1", "invoices-wt-1", None, 4),
    ];
    sqlx::query(
        "INSERT INTO projects.pair_samples (pair_key, chance, is_held, held_until)
         SELECT unnest($1::text[]), 0.2, true, now() + interval '1 day'",
    )
    .bind(keys_of(&candidates))
    .execute(persist.pool())
    .await?;

    let found = suggest(&decider, &candidates, &HashSet::new()).await?;
    assert!(found.offers.is_empty());
    assert_eq!(found.held_back, 1);
    settled(&persist).await;
    let kept: (String, Value, Option<String>, String) =
        sqlx::query_as("SELECT action, effective, overridden_by, status FROM decisions.effects")
            .fetch_one(persist.pool())
            .await?;
    let no_action = ("none".to_owned(), "no_action".to_owned());
    assert_eq!((kept.0, kept.3), no_action);
    assert_eq!(
        kept.1,
        json!(true),
        "what mike would have done without the draw"
    );
    assert_eq!(kept.2.as_deref(), Some(HELD_BACK));

    let owner = seed_project(persist.pool(), "/held/reviewer").await?;
    let reviewer: Uuid = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, kind, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, 'interactive', now(), now()) RETURNING session_uuid",
    )
    .bind(owner)
    .fetch_one(persist.pool())
    .await?;
    let drawn = mike_features::point_evidence::blind::draw(&persist, POINT, reviewer).await?;
    assert!(drawn.is_some());
    let is_uniform: bool = sqlx::query_scalar("SELECT is_uniform FROM decisions.blind_checks")
        .fetch_one(persist.pool())
        .await?;
    assert!(is_uniform);
    assert_eq!(what_became_of(&persist).await?.0, false);

    assert_eq!(samples::release(&persist).await?, 1);
    let found = suggest(&decider, &candidates, &HashSet::new()).await?;
    assert_eq!((found.offers.len(), found.held_back), (1, 0));
    settled(&persist).await;
    assert!(
        what_became_of(&persist).await?.0,
        "asking to see it gives the answer away"
    );
    offers::keep(&persist, &found.offers).await?;
    assert_eq!(offers::confirm_offered(&persist).await?, 1);
    persist.pool().close().await;
    db.cleanup().await
}
