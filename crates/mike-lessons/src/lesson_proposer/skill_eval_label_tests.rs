use std::sync::Arc;

use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, acquire_ephemeral_db};

fn answer(skill: &str) -> Value {
    json!({"type": "choice", "choice": skill, "probabilities": {skill: 0.9}})
}

async fn stub(first: &str, second: &str) -> MockServer {
    let server = MockServer::start().await;
    let body = json!({
        "model": "small-1",
        "answers": {"message_1": answer(first), "message_2": answer(second)},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    });
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn queries() -> Vec<TriggerQuery> {
    vec![
        TriggerQuery {
            query: "deploy the proxy".to_owned(),
            should_trigger: true,
        },
        TriggerQuery {
            query: "rename a variable".to_owned(),
            should_trigger: false,
        },
    ]
}

async fn labels(persist: &PersistHandle) -> anyhow::Result<Vec<(String, String)>> {
    let rows = sqlx::query!(
        "SELECT o.label, o.label_source FROM decisions.outcomes o
           JOIN decisions.records r ON r.id = o.record_id
          WHERE r.point = 'skill_trigger'"
    )
    .fetch_all(persist.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.label, r.label_source))
        .collect())
}

async fn run(first: &str, second: &str) -> anyhow::Result<Option<Vec<(String, String)>>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let persist = db.persist().await?;
    let server = stub(first, second).await;
    let env = DecisionEnv::new(
        persist.clone(),
        true,
        Arc::new(typed_stub::overlay(&server.uri())),
    );
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "test/model".to_owned(),
        Some(server.uri()),
        None,
    )?;
    let jev = JevTrigger::new(Some(&env)).ok_or_else(|| anyhow::anyhow!("no decider"))?;
    let entries = vec![
        ("deploy-proxy".to_owned(), "Deploy the proxy".to_owned()),
        ("db-migrations".to_owned(), "Write migrations".to_owned()),
    ];
    let offer = Offer {
        draft_id: None,
        name: "deploy-proxy",
        entries: &entries,
        project: "a project",
        made_from: &[],
    };
    let queries = queries();
    let picked: Vec<&TriggerQuery> = queries.iter().collect();
    ask_batch(&client, Some(&jev), PROMPT, &offer, 0, &picked).await?;
    let found = labels(&persist).await?;
    persist.pool().close().await;
    db.cleanup().await?;
    Ok(Some(found))
}

#[tokio::test]
async fn skill_trigger_batch_matching_the_expected_triggers_is_labelled_right() -> anyhow::Result<()>
{
    let Some(found) = run("deploy-proxy", "none").await? else {
        return Ok(());
    };
    assert_eq!(
        found,
        vec![("right".to_owned(), "expected_trigger".to_owned())]
    );
    Ok(())
}

#[tokio::test]
async fn skill_trigger_batch_contradicting_the_expected_triggers_is_labelled_wrong()
-> anyhow::Result<()> {
    let Some(found) = run("none", "deploy-proxy").await? else {
        return Ok(());
    };
    assert_eq!(
        found,
        vec![("wrong".to_owned(), "expected_trigger".to_owned())]
    );
    Ok(())
}

async fn drafts<const N: usize>(
    persist: &PersistHandle,
    named: [(&str, &str); N],
) -> anyhow::Result<[i64; N]> {
    let (folders, statuses): (Vec<&str>, Vec<&str>) = named.into_iter().unzip();
    let ids: Vec<i64> = sqlx::query_scalar(
        "WITH project AS (
             INSERT INTO projects.projects (project_path, display_name)
             VALUES ('/drafts/' || gen_random_uuid(), 'drafts') RETURNING id)
         INSERT INTO memory.skill_drafts
                (project_id, folder, lesson_watermark, lesson_ids, model, description, skill_md,
                 reference_files, trigger_queries, status, evaluated_at)
         SELECT project.id, d.folder, 1, '{1}', 'm', 'does it', 'text', '[]', '[]', d.status,
                CASE WHEN d.status <> 'evaluating' THEN now() END
           FROM project, unnest($1::text[], $2::text[]) WITH ORDINALITY AS d (folder, status, at)
          ORDER BY d.at RETURNING id",
    )
    .bind(folders)
    .bind(statuses)
    .fetch_all(persist.pool())
    .await?;
    ids.try_into()
        .map_err(|_| anyhow::anyhow!("one id for each draft"))
}

fn chooses_the_wanted_skill(request: &wiremock::Request) -> ResponseTemplate {
    let asked: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let questions = asked["questions"].as_object().cloned().unwrap_or_default();
    let answers: serde_json::Map<String, Value> = questions
        .into_iter()
        .map(|(key, question)| {
            let offered = |skill: &str| question["criteria"][skill].is_string();
            let wanted = if key != "message_1" {
                "none"
            } else if offered("skill-60") {
                "skill-60"
            } else if offered("skill-05") {
                "skill-05"
            } else {
                "none"
            };
            (key, answer(wanted))
        })
        .collect();
    ResponseTemplate::new(200).set_body_json(json!({ "answers": answers }))
}

#[tokio::test]
async fn a_skill_after_the_fifty_second_is_found_in_rounds_that_each_hold_few_skills()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(chooses_the_wanted_skill)
        .mount(&server)
        .await;
    let env = DecisionEnv::new(
        persist.clone(),
        true,
        Arc::new(typed_stub::overlay(&server.uri())),
    );
    let jev = JevTrigger::new(Some(&env)).ok_or_else(|| anyhow::anyhow!("no decider"))?;
    let entries: Vec<(String, String)> = (0..67)
        .map(|n| (format!("skill-{n:02}"), format!("does thing {n}")))
        .chain([("tools:skill-70".to_owned(), "does thing 70".to_owned())])
        .collect();
    let [own, other, of_a_plugin, _, _] = drafts(
        &persist,
        [
            ("skill-60", "evaluating"),
            ("skill-05", "accepted"),
            ("skill-70", "accepted"),
            ("skill-06", "rejected"),
            ("not-offered", "accepted"),
        ],
    )
    .await?;
    let made_from = jev.made_from(own, &entries, &[77]).await?;
    let offer = Offer {
        draft_id: None,
        name: "skill-60",
        entries: &entries,
        project: "a project",
        made_from: &made_from,
    };

    let picked = skill_eval_pick::ask_batch(&jev, &offer, &["do thing 60", "say hello"])
        .await
        .ok_or_else(|| anyhow::anyhow!("no answer"))?;

    assert_eq!(picked.choices[0].load, vec!["skill-60".to_owned()]);
    assert!(picked.choices[1].load.is_empty());
    trace::settled(&persist).await;
    let named: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT s.kind, s.id
           FROM decisions.snapshots n
           JOIN decisions.opportunities o ON o.id = n.opportunity_id AND o.point = $1
                AND o.group_key LIKE 'draft:skill-60@%'
          CROSS JOIN LATERAL jsonb_to_recordset(n.sources) AS s (kind text, id text)
          ORDER BY 1, 2",
    )
    .bind(skill_eval_pick::POINT)
    .fetch_all(persist.pool())
    .await?;
    let mut expected: Vec<(String, String)> = [own, other, of_a_plugin]
        .iter()
        .map(|id| ("skill_draft".to_owned(), id.to_string()))
        .chain([("request".to_owned(), "77".to_owned())])
        .collect();
    expected.sort();
    assert_eq!(named, expected);
    let sent = server.received_requests().await.unwrap_or_default();
    assert_eq!(sent.len(), 3);
    for request in &sent {
        let asked: Value = serde_json::from_slice(&request.body)?;
        let options = asked["questions"]["message_1"]["criteria"].as_object();
        assert!(options.is_some_and(|options| options.len() <= 52));
    }
    persist.pool().close().await;
    db.cleanup().await
}
