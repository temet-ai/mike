use crate::store::persistence::dossier_repo::DossierPersist as _;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::llm::decisions::operator_text::asked_by_operator;
use crate::store::persistence::{PersistError, PersistHandle};

pub fn classify_ask_kind(is_first: bool, text: &str) -> &'static str {
    if is_first {
        return "initial";
    }
    if crate::wire::machine_text::classify(text).is_some() {
        return "clarification";
    }
    const CORRECTION_MARKERS: &[&str] = &[
        "actually,",
        "actually ",
        "no, ",
        "no—",
        "no--",
        "that's wrong",
        "that's not",
        "not what i",
        "not what you",
        "you didn't",
        "you missed",
        "wrong,",
        "instead of",
        "don't do",
        "stop doing",
    ];
    let lower = text.to_lowercase();
    if CORRECTION_MARKERS.iter().any(|m| lower.contains(m)) {
        "correction"
    } else {
        "clarification"
    }
}

pub fn operator_ask(text: &str) -> Option<String> {
    if crate::wire::genuine::is_tool_prompt(text) {
        return None;
    }
    asked_by_operator(text)
}

fn log_session_not_resolved_for_ledger_append(session_uuid: Uuid) {
    debug!(
        session_id = %session_uuid,
        "steerer fleet: ask-ledger append — session not resolved yet, skipping"
    );
}

fn log_session_resolve_failed_for_ledger_append(session_uuid: Uuid, e: &PersistError) {
    warn!(
        session_id = %session_uuid,
        error = %e,
        "steerer fleet: ask-ledger append — session resolve failed"
    );
}

async fn resolve_session_db_id_for_ledger(ph: &PersistHandle, session_uuid: Uuid) -> Option<i64> {
    match ph.resolve_session_db_id(&session_uuid.to_string()).await {
        Ok(Some(id)) => Some(id),
        Ok(None) => {
            log_session_not_resolved_for_ledger_append(session_uuid);
            None
        }
        Err(e) => {
            log_session_resolve_failed_for_ledger_append(session_uuid, &e);
            None
        }
    }
}

async fn is_first_ask_ledger_entry(ph: &PersistHandle, session_uuid: Uuid) -> bool {
    match ph.dossier().fetch_ask_ledger(session_uuid, 1).await {
        Ok(rows) => rows.is_empty(),
        Err(e) => {
            warn!(
                session_id = %session_uuid,
                error = %e,
                "steerer fleet: ask-ledger append — existing-entries check failed, assuming not-first"
            );
            false
        }
    }
}

pub async fn append_ask_ledger_entry_for_turn(
    ph: &PersistHandle,
    session_uuid: Uuid,
    raw_id: i64,
    text: &str,
    decider: Option<&crate::llm::decisions::point::Decider>,
) {
    let Some(typed) = operator_ask(text) else {
        return;
    };
    let text = typed.as_str();
    let Some(session_db_id) = resolve_session_db_id_for_ledger(ph, session_uuid).await else {
        return;
    };
    let is_first = is_first_ask_ledger_entry(ph, session_uuid).await;
    let kind = classify_ask_kind(is_first, text);
    let entry = crate::store::persistence::memory_ask_ledger::NewAskLedgerEntry {
        session_id: session_db_id,
        request_id: Some(raw_id),
        operator_turn_id: None,
        kind,
        kind_source: "keyword",
        content: text,
    };
    match ph.dossier().append_ask_ledger_entry(&entry).await {
        Ok(Some(_)) if kind != "initial" => {
            refine_kind_with_jev(ph, decider, session_db_id, raw_id, text).await;
        }
        Ok(_) => {}
        Err(e) => {
            warn!(
                session_id = %session_uuid,
                kind,
                error = %e,
                "steerer fleet: ask-ledger append failed"
            );
        }
    }
}

async fn refine_kind_with_jev(
    ph: &PersistHandle,
    decider: Option<&crate::llm::decisions::point::Decider>,
    session_db_id: i64,
    raw_id: i64,
    text: &str,
) {
    use crate::steerer::correction_classifier as classifier;
    let Some(decider) = decider else {
        return;
    };
    let said = classifier::Said {
        session_id: session_db_id,
        message_id: raw_id,
        text,
    };
    let exchange = match classifier::turn_the_message_answers(ph, said).await {
        classifier::Answers::Turn(exchange) => exchange,
        classifier::Answers::NoTurn => return,
        classifier::Answers::Unclear => return classifier::left_open(decider, said),
    };
    let message = classifier::Message {
        session_db_id,
        request_id: raw_id,
        operator_text: text,
        exchange: &exchange,
        interjection: None,
    };
    if let Some(classified) = classifier::classify(decider, &message).await.ask {
        classifier::store(ph, raw_id, &classified).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_ask_kind_first_entry_is_initial_regardless_of_wording() {
        assert_eq!(
            classify_ask_kind(true, "actually, no, that's wrong"),
            "initial"
        );
    }

    #[test]
    fn classify_ask_kind_correction_marker_detected() {
        assert_eq!(
            classify_ask_kind(false, "actually, that's not what I asked for"),
            "correction"
        );
        assert_eq!(
            classify_ask_kind(false, "no, stop doing that"),
            "correction"
        );
    }

    #[test]
    fn classify_ask_kind_teammate_relayed_report_never_correction() {
        let text = "Another Claude session sent a message:\n\
                     <teammate-message teammate_id=\"verify-121\" color=\"blue\" summary=\"Full #121 verdict\">\n\
                     I pulled the actual tool-call transcript for the commit's own session — \
                     request 242376: curl against the **actually running proxy** → HTTP_STATUS:200.\n\
                     </teammate-message>";
        assert_ne!(classify_ask_kind(false, text), "correction");
    }

    #[test]
    fn classify_ask_kind_any_machine_authored_text_never_correction() {
        let teammate_26 = "<teammate-message teammate_id=\"team-lead\" summary=\"Verify #121 resolved-as-fixed claim\">\n\
                            Independent acceptance verification. Repo: /Users/vimes/projects/temet/temet-proxy (branch main).\n\
                            </teammate-message>";
        let teammate_27 = "<teammate-message teammate_id=\"team-lead\" summary=\"Verify #124-DB slice (029b7eed)\">\n\
                            Independent acceptance verification. Repo: /Users/vimes/projects/temet/temet-proxy (branch main).\n\
                            </teammate-message>";
        let hook_38 = "Stop hook feedback:\nyou have 1 unacknowledged cross-session message(s); handle them, \
                        then acknowledge: curl -X POST http://127.0.0.1:9989/api/sessions/x/messages/y/ack";
        let wake_42 = "Fleet coordinator cycle wake (steerer-firing-model successor run): (1) heartbeat + inbox; \
                        (2) poll worker heads rust-a ac524070 / rust-b 5851e710 / observer ca7a3985 via get_session_head.";
        let hook_with_marker = "Stop hook feedback:\nactually, you missed an ack — handle it.";

        for specimen in [teammate_26, teammate_27, hook_38, wake_42, hook_with_marker] {
            assert_ne!(
                classify_ask_kind(false, specimen),
                "correction",
                "machine-authored text must not arm #114: {specimen}"
            );
        }
    }

    #[test]
    fn operator_ask_leaves_out_what_the_client_adds() {
        assert!(operator_ask("please summarise what changed today").is_some());
        for text in [
            "Base directory for this skill: /home/u/.claude/skills/deploy\n\n# Deploy",
            "[Image: original 1440x2857, displayed at 1298x2576. Multiply coordinates by 1.11 to map to original image.]",
            "/compact",
        ] {
            assert_eq!(operator_ask(text), None, "{text}");
        }
        let command = "/statusline can we remove the items in the statusline";
        assert_eq!(operator_ask(command).as_deref(), Some(command));
        assert_eq!(
            operator_ask("[Image #1] this one is blurry[Image: source: /tmp/1.png]").as_deref(),
            Some("[Image #1] this one is blurry")
        );
    }

    #[test]
    fn classify_ask_kind_defaults_to_clarification() {
        assert_eq!(
            classify_ask_kind(false, "also add a test for the edge case"),
            "clarification"
        );
    }
}
