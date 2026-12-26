use crate::session_state::origin::drives_the_process;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use std::collections::HashMap;

use crate::store::persistence::prompt_classification::{ReclassifyRow, capture_rule_code};
use crate::store::persistence::prompt_stream::StreamRow;
use crate::store::persistence::turn_facts::{OpenedByRow, PromptToClassify, TurnRecord};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::wire::genuine::repeat::repeat_key;
use crate::wire::genuine::stream::StreamMessage;
use crate::wire::genuine::{
    CLASSIFIER_VERSION, CaptureRule, DispositionClass, OpeningLaunch, PromptClass, PromptInput,
    PromptKind, SessionPromptFacts, classify_prompt,
};

fn classify_stored(prompt: &PromptToClassify) -> PromptClass {
    let opening = OpeningLaunch {
        launcher: prompt.launcher.clone(),
        has_brief: prompt.has_brief,
    };
    classify_prompt(&PromptInput {
        text: &prompt.human_prompt,
        last_user_message: Some(&prompt.last_user_message),
        author: &prompt.author,
        has_agent_id: prompt.has_agent_id,
        session: SessionPromptFacts::of(prompt.user_agent.as_deref(), Some(&opening)).driven(
            prompt.filed_as_a_programs
                || drives_the_process(prompt.origin_header.as_deref(), prompt.session_uuid),
        ),
    })
}

pub fn start_classes(prompts: &[PromptToClassify]) -> HashMap<i64, DispositionClass> {
    prompts
        .iter()
        .map(|prompt| (prompt.request_id, classify_stored(prompt).kind))
        .filter(|(_, kind)| *kind != PromptKind::Empty)
        .map(|(request_id, kind)| (request_id, kind.class()))
        .collect()
}

fn reclassify_row(prompt: &PromptToClassify) -> ReclassifyRow {
    let class = classify_stored(prompt);
    ReclassifyRow {
        request_id: prompt.request_id,
        session_id: prompt.session_id,
        kind: class.kind.stored_code().to_string(),
        rule: class.rule.map(|rule| capture_rule_code(rule).to_string()),
        repeat_key: repeat_key(&prompt.human_prompt),
        version: CLASSIFIER_VERSION.to_string(),
    }
}

pub async fn relabel(
    persist: &PersistHandle,
    prompts: &[PromptToClassify],
) -> Result<(), PersistError> {
    let rows: Vec<ReclassifyRow> = prompts
        .iter()
        .map(reclassify_row)
        .filter(|row| row.kind != PromptKind::Empty.stored_code())
        .collect();
    persist.reclassify_batch(&rows).await?;
    Ok(())
}

pub async fn ensure_classifications(
    persist: &PersistHandle,
    session_ids: &[i64],
) -> Result<u64, PersistError> {
    let pending = persist
        .dossier()
        .load_prompts_needing_classification(session_ids, CLASSIFIER_VERSION)
        .await?;
    if pending.is_empty() {
        return Ok(0);
    }
    let rows: Vec<ReclassifyRow> = pending.iter().map(reclassify_row).collect();
    let outcome = persist.reclassify_batch(&rows).await?;
    Ok(outcome.updated + outcome.inserted)
}

pub async fn classify_operator_prompts_typed_in_loops(
    persist: &PersistHandle,
    session_ids: &[i64],
) -> Result<u64, PersistError> {
    let classified = ensure_classifications(persist, session_ids).await?;
    let unread = persist
        .dossier()
        .load_operator_prompts_typed_in_loops(session_ids, CLASSIFIER_VERSION)
        .await?;
    let rows: Vec<ReclassifyRow> = unread.iter().map(reclassify_row).collect();
    let outcome = persist.reclassify_batch(&rows).await?;
    Ok(classified + outcome.updated + outcome.inserted)
}

fn capture_rule_of(code: Option<&str>) -> Option<CaptureRule> {
    match code {
        Some("a") => Some(CaptureRule::A),
        Some("c") => Some(CaptureRule::C),
        Some("envelope") => Some(CaptureRule::Envelope),
        Some("session") => Some(CaptureRule::Session),
        _ => None,
    }
}

pub fn stream_message(row: &StreamRow) -> Option<StreamMessage> {
    let kind = PromptKind::from_stored_code(row.kind_code.as_deref()?)?;
    Some(StreamMessage {
        request_id: row.request_id,
        at: row.created_at,
        capture: PromptClass::new(kind, capture_rule_of(row.rule.as_deref())),
        repeat_key: row.repeat_key.clone(),
        turn_id: row.turn_id,
    })
}

pub fn group_streams(rows: &[StreamRow]) -> HashMap<i64, Vec<StreamMessage>> {
    let mut grouped: HashMap<i64, Vec<StreamMessage>> = HashMap::new();
    for row in rows {
        if let Some(message) = stream_message(row) {
            grouped.entry(row.session_id).or_default().push(message);
        }
    }
    grouped
}

fn opened_by_code(class: Option<DispositionClass>) -> &'static str {
    match class {
        Some(DispositionClass::Operator) => "operator",
        Some(DispositionClass::Launcher) => "launcher",
        Some(DispositionClass::LaneForeign) => "agent",
        _ => "machine",
    }
}

fn start_class(stream: &[StreamMessage], start_request_id: i64) -> Option<DispositionClass> {
    stream
        .binary_search_by_key(&start_request_id, |message| message.request_id)
        .ok()
        .map(|index| stream[index].capture.kind.class())
}

fn new_opener(stored: Option<&str>, class: Option<DispositionClass>) -> Option<&'static str> {
    match (stored, class) {
        (None, class) => Some(opened_by_code(class)),
        (Some("operator"), Some(class)) if class != DispositionClass::Operator => {
            Some(opened_by_code(Some(class)))
        }
        _ => None,
    }
}

pub fn derive_opened_by(
    streams: &HashMap<i64, Vec<StreamMessage>>,
    reread: &HashMap<i64, DispositionClass>,
    turns: &mut [TurnRecord],
) -> Vec<OpenedByRow> {
    turns
        .iter_mut()
        .filter_map(|turn| {
            let class = reread.get(&turn.start_request_id).copied().or_else(|| {
                streams
                    .get(&turn.session_id)
                    .and_then(|stream| start_class(stream, turn.start_request_id))
            });
            let opened_by = new_opener(turn.opened_by.as_deref(), class)?;
            turn.opened_by = Some(opened_by.to_owned());
            Some(OpenedByRow {
                turn_id: turn.turn_id,
                opened_by: opened_by.to_owned(),
            })
        })
        .collect()
}
