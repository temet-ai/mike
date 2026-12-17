use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::actor_gate_tests::{client, turn};
use super::calibration_input::block_for;
use super::{GuardTurn, Question};
use crate::cross_session::CrossSessionSnapshot;
use crate::scoped_work::{ActorId, Executor, SubjectRef, WorkClaim, WorkKey, execution};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::scoped_work::inputs::{Completion, Input};

fn step_changed_at(changed: DateTime<Utc>) -> Input {
    Input {
        claim: WorkClaim {
            id: 1,
            key: WorkKey {
                subject: SubjectRef::Session(1),
                actor: ActorId {
                    kind: "fleet_steerer".to_owned(),
                    instance: "guard".to_owned(),
                },
                purpose: "steering".to_owned(),
            },
            generation: 1,
            fence: 1,
            executor: Executor {
                machine: Uuid::nil(),
                boot_id: 1,
            },
            expires_at: changed + Duration::hours(2),
            input_turn_id: Some(1),
            input_changed_at: changed,
        },
        item: 1,
        revision: 1,
        event: "response".to_owned(),
        source_id: 1,
        request_id: Some(1),
        failures: 0,
        session_uuid: Uuid::nil(),
        answers: None,
        paid_call: None,
    }
}

fn line(turn: &GuardTurn<'_>) -> Option<String> {
    let mut live = CrossSessionSnapshot::default();
    live.settings.input_mode = "live".to_owned();
    block_for(&live, &[(Question::Relapse, 0.75)], None, turn.asked_at()).map(|b| b.text)
}

#[tokio::test]
async fn the_calibration_line_is_the_same_on_every_attempt() -> anyhow::Result<()> {
    let persist = PersistHandle::unreachable_for_tests()?;
    let llm = client()?;
    let changed = Utc::now() - Duration::hours(3);
    let step = step_changed_at(changed);
    let mut lines = Vec::new();
    for hours in [2, 1] {
        let mut attempt = turn(&persist, &llm, 1);
        attempt.now = Utc::now() - Duration::hours(hours);
        assert_eq!(attempt.asked_at(), attempt.now);
        execution::scoped(&persist, &step, async {
            lines.push(line(&attempt));
            Completion::Empty
        })
        .await;
    }
    let stamp = format!("as_of={}", changed.format("%Y-%m-%dT%H:%M:%SZ"));
    assert!(lines[0].as_ref().is_some_and(|l| l.contains(&stamp)));
    assert_eq!(lines[0], lines[1]);
    Ok(())
}
