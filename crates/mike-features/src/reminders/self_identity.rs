use crate::proxy::remote_control::inject::PushDeps;
use crate::store::models::ReminderSource;
use crate::store::models::RequestId;
use crate::store::models::SELF_IDENTITY_ID_LINE;

use super::{RemindersOutcome, push_or_append_reminder};

pub struct SelfIdentityRequest<'a> {
    pub body_bytes: &'a [u8],
    pub session_id: &'a str,
    pub request_id: RequestId,
    pub push_deps: &'a PushDeps,
}

pub async fn apply_self_identity(req: SelfIdentityRequest<'_>) -> RemindersOutcome {
    let SelfIdentityRequest {
        body_bytes,
        session_id,
        request_id,
        push_deps,
    } = req;

    push_or_append_reminder(super::PushOrAppendRequest {
        push_deps,
        session_id,
        body_bytes,
        source: ReminderSource::SelfIdentity,
        reminder_text: self_identity_text(session_id),
        source_finding_ids: Vec::new(),
        source_request_id: 0,
        request_id,
    })
    .await
}

pub fn self_identity_text(session_id: &str) -> String {
    crate::wire::system_reminder::block(
        crate::wire::system_reminder::Producer::SelfIdentity,
        &format!("{SELF_IDENTITY_ID_LINE}{session_id}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reminders::test_support::noop_push_deps;
    use crate::store::models::RequestId;

    fn user_turn_body() -> Vec<u8> {
        serde_json::json!({
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "hi"}]}
            ]
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn self_identity_text_is_one_line_naming_the_session_id() {
        assert_eq!(
            self_identity_text("abc-123"),
            "<system-reminder source=\"proxy-self-identity\">\nThis Claude Code session's session_id is: abc-123\n</system-reminder>"
        );
    }

    #[tokio::test]
    async fn apply_self_identity_appends_to_a_user_turn() -> anyhow::Result<()> {
        let body = user_turn_body();
        let outcome = apply_self_identity(SelfIdentityRequest {
            body_bytes: &body,
            session_id: "test-session-id",
            request_id: RequestId::next(),
            push_deps: &noop_push_deps(),
        })
        .await;
        let RemindersOutcome::Appended {
            body: new_body,
            reminder_text,
            source_finding_ids,
            source_request_id,
        } = outcome
        else {
            anyhow::bail!("expected Appended for a well-formed user-turn body");
        };
        assert!(reminder_text.contains("test-session-id"));
        assert!(source_finding_ids.is_empty());
        assert_eq!(source_request_id, 0);
        let new_body_str = String::from_utf8(new_body)?;
        assert!(new_body_str.contains("test-session-id"));
        Ok(())
    }

    #[tokio::test]
    async fn apply_self_identity_unchanged_for_a_non_object_body() {
        let outcome = apply_self_identity(SelfIdentityRequest {
            body_bytes: b"not json",
            session_id: "test-session-id",
            request_id: RequestId::next(),
            push_deps: &noop_push_deps(),
        })
        .await;
        assert!(matches!(outcome, RemindersOutcome::Unchanged));
    }

    #[tokio::test]
    async fn apply_self_identity_reasserts_when_the_marker_is_absent_from_a_fresh_body()
    -> anyhow::Result<()> {
        let body = user_turn_body();
        let push_deps = noop_push_deps();
        let first = apply_self_identity(SelfIdentityRequest {
            body_bytes: &body,
            session_id: "repeat-session-id",
            request_id: RequestId::next(),
            push_deps: &push_deps,
        })
        .await;
        assert!(matches!(first, RemindersOutcome::Appended { .. }));

        crate::held_blocks::begin("repeat-session-id", 2, &body);
        let second = apply_self_identity(SelfIdentityRequest {
            body_bytes: &body,
            session_id: "repeat-session-id",
            request_id: RequestId::next(),
            push_deps: &push_deps,
        })
        .await;
        assert!(
            matches!(second, RemindersOutcome::Appended { .. }),
            "a body that never carried the identity marker (compaction dropped it, or it \
             simply never arrived) must have it asserted again, even for a session that \
             already received it once"
        );
        Ok(())
    }

    #[tokio::test]
    async fn apply_self_identity_suppresses_a_second_delivery_while_the_marker_is_still_present()
    -> anyhow::Result<()> {
        let body = user_turn_body();
        let push_deps = noop_push_deps();
        let first = apply_self_identity(SelfIdentityRequest {
            body_bytes: &body,
            session_id: "repeat-session-id",
            request_id: RequestId::next(),
            push_deps: &push_deps,
        })
        .await;
        let RemindersOutcome::Appended {
            body: injected_body,
            ..
        } = first
        else {
            anyhow::bail!("expected Appended for a well-formed user-turn body");
        };

        let second = apply_self_identity(SelfIdentityRequest {
            body_bytes: &injected_body,
            session_id: "repeat-session-id",
            request_id: RequestId::next(),
            push_deps: &push_deps,
        })
        .await;
        let RemindersOutcome::Suppressed { reason } = second else {
            anyhow::bail!(
                "expected the second delivery to be suppressed while the marker is still \
                 present in this request's own history"
            );
        };
        assert_eq!(reason, crate::injection::ALREADY_IN_REQUEST);
        Ok(())
    }
}
