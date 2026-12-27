use uuid::Uuid;

use super::*;

const MAIN: (&TurnOrigin, bool) = (&TurnOrigin::Primary, false);
const AGENT: (&TurnOrigin, bool) = (&TurnOrigin::Subagent, true);

fn session() -> String {
    Uuid::new_v4().to_string()
}

#[test]
fn last_model_after_a_switch_is_the_new_one() {
    let session = session();
    assert_eq!(last(&session), None);
    seen(
        &session,
        (&TurnOrigin::PrimaryFirst, false),
        Some("claude-opus-5-5"),
    );
    seen(&session, MAIN, Some("claude-opus-5-6"));
    assert_eq!(last(&session).as_deref(), Some("claude-opus-5-6"));
}

#[test]
fn last_model_after_a_main_request_without_one_is_unknown() {
    let session = session();
    seen(&session, MAIN, Some("claude-opus-5-6"));
    seen(&session, MAIN, None);
    assert_eq!(last(&session), None);
}

#[test]
fn last_model_beside_side_calls_stays() {
    let session = session();
    seen(&session, MAIN, Some("claude-opus-5-6"));
    for origin in [
        TurnOrigin::TitleSidecar,
        TurnOrigin::QuotaProbe,
        TurnOrigin::CountTokensSidecar,
    ] {
        seen(&session, (&origin, false), Some("claude-haiku-5-5"));
    }
    assert_eq!(last(&session).as_deref(), Some("claude-opus-5-6"));
}

#[test]
fn last_model_beside_a_subagent_is_known_only_when_both_run_the_same() {
    let session = session();
    seen(&session, AGENT, Some("claude-haiku-5-5"));
    assert_eq!(last(&session), None);
    seen(&session, MAIN, Some("claude-opus-5-6"));
    seen(&session, AGENT, Some("claude-opus-5-6"));
    assert_eq!(last(&session).as_deref(), Some("claude-opus-5-6"));
    seen(
        &session,
        (&TurnOrigin::Primary, true),
        Some("claude-haiku-5-5"),
    );
    assert_eq!(last(&session), None);
    seen(&session, MAIN, Some("claude-opus-5-6"));
    assert_eq!(last(&session).as_deref(), Some("claude-opus-5-6"));
}

#[tokio::test]
async fn serving_model_is_the_requests_own_and_only_for_its_session() {
    let (session, other) = (session(), session());
    seen(&session, MAIN, Some("claude-opus-5-5"));
    assert_eq!(serving(&session), None, "no request is being served");
    let found = within(&session, Some("claude-opus-5-6"), async {
        (serving(&session), serving(&other))
    })
    .await;
    assert_eq!(found, (Some("claude-opus-5-6".to_owned()), None));
    let unknown = within(&session, None, async { serving(&session) }).await;
    assert_eq!(unknown, None, "the previous model does not stand in");
}
