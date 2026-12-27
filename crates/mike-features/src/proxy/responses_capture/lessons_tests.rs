use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

use crate::config::ProxyConfig;
use crate::pipeline::RequestStage;
use crate::proxy::responses_capture::conversation_test_support::{Codex, TUI, message};
use crate::quiescence_worker::sweep::SweepContext;
use crate::rerank_nightly::PairsPhase;
use crate::session_state::client_model;
use crate::state::AppState;
use crate::state::lesson_hooks::{
    HookFuture, LessonAttribution, LessonHooks, LessonStage, PromptAsk, PromptContext,
    SupplyCapture,
};
use crate::store::updater::ResponseHook;
use crate::wire::manifest::ManifestBuilder;

const LESSON: i64 = 41;

#[derive(Default)]
struct Asked {
    prompts: Vec<(String, Option<String>, Vec<i64>)>,
    models: Vec<Option<String>>,
    requests: Vec<u64>,
    supplied: Vec<(u64, Vec<i64>)>,
}

#[derive(Default)]
struct Teacher(Mutex<Asked>);

impl Teacher {
    fn with<T>(&self, read: impl FnOnce(&mut Asked) -> T) -> T {
        read(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl LessonHooks for Teacher {
    fn stage(&self, _: LessonStage) -> Option<Box<dyn RequestStage>> {
        None
    }

    fn pairs_phase(&self) -> Option<Arc<dyn PairsPhase>> {
        None
    }

    fn response_hook(&self, _: &ProxyConfig, _: Option<bool>) -> Option<Arc<dyn ResponseHook>> {
        None
    }

    fn label_mod_lessons(&self, _: &[u8], _: &mut ManifestBuilder) -> Vec<i64> {
        Vec::new()
    }

    fn spawn_supply_records(&self, _: &AppState, capture: SupplyCapture<'_>) {
        self.with(|asked| {
            asked
                .supplied
                .push((capture.request_id.as_u64(), capture.proxy_lessons.to_vec()));
        });
    }

    fn attribute(&self, _: &AppState, _: LessonAttribution<'_>) {}

    fn prompt_context<'a>(
        &'a self,
        _: &'a AppState,
        ask: PromptAsk<'a>,
    ) -> HookFuture<'a, Option<PromptContext>> {
        let lesson = self.with(|asked| {
            asked.requests.push(ask.request_id.as_u64());
            asked.prompts.push((
                ask.prompt.to_owned(),
                ask.last_answer.map(str::to_owned),
                ask.held.clone(),
            ));
            LESSON + i64::try_from(asked.prompts.len()).unwrap_or(0)
        });
        Box::pin(async move {
            let model = client_model::serving(&ask.session.to_string());
            self.with(|asked| asked.models.push(model));
            (ask.prompt != "nothing to add").then(|| PromptContext {
                text: format!("lesson {lesson}"),
                lessons: vec![lesson],
                ..PromptContext::default()
            })
        })
    }

    fn proposer_tick<'a>(&'a self, _: &'a SweepContext<'a>, _: u64, _: bool) -> HookFuture<'a> {
        Box::pin(async {})
    }
}

async fn taught() -> anyhow::Result<Option<(Codex, Arc<Teacher>)>> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(None);
    };
    let mut host = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    host.persist = Some(codex.harness.persist.clone());
    host.store
        .write()
        .await
        .set_persist(codex.harness.persist.clone());
    let teacher = Arc::new(Teacher::default());
    host.install_lesson_hooks(teacher.clone());
    codex.harness.state.host = Some(Arc::new(host));
    Ok(Some((codex, teacher)))
}

async fn sent(codex: &Codex) -> anyhow::Result<Vec<String>> {
    let requests = codex.upstream.received_requests().await.unwrap_or_default();
    let last = requests
        .last()
        .ok_or_else(|| anyhow::anyhow!("nothing was sent"))?;
    let body: Value = serde_json::from_slice(&last.body)?;
    Ok(body["input"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| match item.pointer("/content/0/text") {
            Some(text) => text
                .as_str()
                .and_then(|text| text.lines().last())
                .unwrap_or_default()
                .to_owned(),
            None => item["type"].as_str().unwrap_or_default().to_owned(),
        })
        .collect())
}

#[tokio::test]
async fn a_prompts_lessons_stay_behind_it_in_every_later_request() -> anyhow::Result<()> {
    let Some((mut codex, teacher)) = taught().await? else {
        return Ok(());
    };
    codex.history.push(message("user", "turn-1", "first"));
    let call = json!({"type": "custom_tool_call", "id": "ctc_1", "call_id": "call_1",
        "name": "exec", "input": "ls"});
    codex.send("turn-1", 200, &[call]).await?;
    assert_eq!(
        sent(&codex).await?,
        ["</environment_context>", "first", "lesson 42"]
    );
    codex.history.push(json!({"type": "custom_tool_call_output",
        "id": "ctco_1", "call_id": "call_1", "output": "a.txt"}));
    codex
        .send("turn-1", 200, &[message("assistant", "turn-1", "Done.")])
        .await?;
    codex.asks("turn-2", "nothing to add", "Right.").await?;
    assert_eq!(
        sent(&codex).await?,
        [
            "</environment_context>",
            "first",
            "lesson 42",
            "custom_tool_call",
            "custom_tool_call_output",
            "Done.",
            "nothing to add"
        ]
    );
    let (prompts, supplied) = teacher.with(|asked| (asked.prompts.clone(), asked.supplied.clone()));
    assert_eq!(
        prompts,
        [
            ("first".into(), None, vec![]),
            ("nothing to add".into(), Some("Done.".into()), vec![42]),
        ]
    );
    let models = teacher.with(|asked| asked.models.clone());
    assert_eq!(models, [Some("gpt-6".to_owned()), Some("gpt-6".to_owned())]);
    let opened: i64 = sqlx::query_scalar(
        "SELECT t.start_request_id FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1 AND t.user_prompt = 'first'",
    )
    .bind(codex.session)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(supplied, [(opened.unsigned_abs(), vec![42])]);
    let quiet: i64 = sqlx::query_scalar(
        "SELECT t.start_request_id FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1 AND t.user_prompt = 'nothing to add'",
    )
    .bind(codex.session)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(
        teacher.with(|asked| asked.requests.clone()),
        [opened.unsigned_abs(), quiet.unsigned_abs()]
    );
    Ok(())
}

#[tokio::test]
async fn a_history_that_lost_its_prompt_starts_a_new_context() -> anyhow::Result<()> {
    let Some((mut codex, teacher)) = taught().await? else {
        return Ok(());
    };
    codex.asks("turn-1", "first", "Done.").await?;
    codex.history = vec![json!({"type": "compaction", "id": "cmp_1", "encrypted_content": "x"})];
    codex.asks("turn-2", "second", "Done.").await?;
    assert_eq!(sent(&codex).await?, ["compaction", "second", "lesson 43"]);
    assert_eq!(
        teacher.with(|asked| asked.prompts[1].clone()),
        ("second".into(), None, vec![])
    );
    let contexts: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.cause, c.reported_by FROM state.session_contexts c
           JOIN sessions.sessions s ON s.id = c.session_id
          WHERE s.session_uuid = $1 ORDER BY c.began_at DESC LIMIT 1",
    )
    .bind(codex.session)
    .fetch_all(codex.harness.persist.pool())
    .await?;
    assert_eq!(contexts, [("compacted".into(), "proxy".into())]);
    Ok(())
}

#[tokio::test]
async fn a_subagents_thread_is_given_no_lessons() -> anyhow::Result<()> {
    let Some((mut codex, teacher)) = taught().await? else {
        return Ok(());
    };
    codex.source = "subagent";
    codex.asks("turn-1", "first", "Done.").await?;
    assert_eq!(sent(&codex).await?, ["</environment_context>", "first"]);
    assert!(teacher.with(|asked| asked.prompts.is_empty()));
    Ok(())
}

#[tokio::test]
async fn mikes_own_assistant_is_passed_through_and_counts_as_a_program() -> anyhow::Result<()> {
    let Some((mut codex, teacher)) = taught().await? else {
        return Ok(());
    };
    codex.agent = "mike_prompt_assistant/0.180.0 (Mac OS 26.5.1; arm64) unknown (mike_prompt_assistant; 0.1.0)";
    codex.asks("turn-1", "first", "Done.").await?;
    assert_eq!(sent(&codex).await?, ["</environment_context>", "first"]);
    assert!(teacher.with(|asked| asked.prompts.is_empty()));
    let opened_by: Option<String> = sqlx::query_scalar(
        "SELECT t.opened_by FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(codex.session)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(opened_by.as_deref(), Some("launcher"));
    Ok(())
}
