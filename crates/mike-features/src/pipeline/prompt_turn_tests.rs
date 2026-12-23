use serde_json::{Value, json};

use super::count;
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::LessonSnapshot;
use crate::reminders::stage_test_support::{StageCtxFixture, make_ctx};
use crate::state::AppState;
use mike_base::lesson_cache::supply_hold::{
    Item, K_TURNS, Mark, Standing, cards_supplied, supplies,
};

struct Sent {
    body: Value,
    prompt: &'static str,
    is_tool_loop: bool,
    origin: TurnOrigin,
    prompt_id: Option<String>,
}

fn sent(body: Value) -> Sent {
    Sent {
        body,
        prompt: "continue",
        is_tool_loop: false,
        origin: TurnOrigin::Primary,
        prompt_id: None,
    }
}

fn whole(messages: u32) -> Value {
    let messages: Vec<Value> = (0..messages)
        .map(|_| json!({"role": "user", "content": "continue"}))
        .collect();
    json!({ "messages": messages })
}

async fn standing_after(requests: Vec<Sent>) -> anyhow::Result<Standing> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let session_id = uuid::Uuid::new_v4().to_string();
    let toggles = state.resolve_session_toggles(&session_id);
    let (filter_cfg, snapshot) = (FilterConfig::default(), LessonSnapshot::default());
    let item = Item::Card(3);
    cards_supplied(&session_id, &[(item, Mark::default())], None);
    for request in requests {
        let ctx = make_ctx(StageCtxFixture {
            state: &state,
            session_toggles: &toggles,
            filter_cfg: &filter_cfg,
            lesson_snapshot: &snapshot,
            turn_origin: &request.origin,
            session_id: &session_id,
            cwd: "proj",
            project_id: None,
            is_tool_loop: request.is_tool_loop,
            subagent_persona: None,
        });
        let headers: Vec<_> = request
            .prompt_id
            .map(|id| ("x-claude-code-prompt-id".to_owned(), id))
            .into_iter()
            .collect();
        let body = request.body.to_string();
        count(&ctx, body.as_bytes(), request.prompt, &headers);
    }
    Ok(supplies(&session_id).standing(item, |_| false))
}

#[tokio::test]
async fn count_longer_conversation_with_the_same_words_is_another_prompt() -> anyhow::Result<()> {
    let requests = (0..=K_TURNS).map(|n| sent(whole(2 * n + 1))).collect();
    assert_eq!(standing_after(requests).await?, Standing::Faded(0.5));
    Ok(())
}

#[tokio::test]
async fn count_continued_thread_takes_the_message_it_follows_for_its_place() -> anyhow::Result<()> {
    let requests = (0..=K_TURNS)
        .map(|n| {
            sent(json!({
                "thread": {"type": "continue", "previous_message_id": format!("msg_{n}")},
                "messages": [{"role": "user", "content": "continue"}],
            }))
        })
        .collect();
    assert_eq!(standing_after(requests).await?, Standing::Faded(0.5));
    Ok(())
}

#[tokio::test]
async fn count_request_sent_again_is_the_same_prompt() -> anyhow::Result<()> {
    let requests = (0..=K_TURNS).map(|_| sent(whole(1))).collect();
    assert_eq!(standing_after(requests).await?, Standing::Held);
    Ok(())
}

#[tokio::test]
async fn count_prompt_sent_again_in_another_shape_is_one_prompt_by_its_id() -> anyhow::Result<()> {
    let requests = (0..=K_TURNS)
        .map(|n| Sent {
            prompt_id: Some("prompt-1".to_owned()),
            ..sent(whole(2 * n + 1))
        })
        .collect();
    assert_eq!(standing_after(requests).await?, Standing::Held);
    Ok(())
}

#[tokio::test]
async fn count_same_body_with_another_prompt_id_is_another_prompt() -> anyhow::Result<()> {
    let requests = (0..=K_TURNS)
        .map(|n| Sent {
            prompt_id: Some(format!("prompt-{n}")),
            ..sent(whole(1))
        })
        .collect();
    assert_eq!(standing_after(requests).await?, Standing::Faded(0.5));
    Ok(())
}

#[tokio::test]
async fn count_tool_loop_empty_prompt_and_subagent_requests_are_no_prompts() -> anyhow::Result<()> {
    let requests = (0..=K_TURNS)
        .flat_map(|n| {
            [
                Sent {
                    is_tool_loop: true,
                    ..sent(whole(3 * n + 1))
                },
                Sent {
                    prompt: " ",
                    ..sent(whole(3 * n + 2))
                },
                Sent {
                    origin: TurnOrigin::Subagent,
                    ..sent(whole(3 * n + 3))
                },
            ]
        })
        .collect();
    assert_eq!(standing_after(requests).await?, Standing::Held);
    Ok(())
}
