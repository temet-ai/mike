use super::{EvalWindow, WindowState};
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::session_state::actors::calls::current_view;
use crate::steerer::checklist_point::{self, Checked, Criterion, Evidence, Part};
use crate::steerer::registry::Steerer;
use crate::steerer::verdict::SteererVerdict;

pub struct JevChecklist {
    decider: Option<Decider>,
    checked: Checked,
}

async fn decider_for(window: &EvalWindow<'_>) -> Option<Decider> {
    let persist = window.ctx.persist.as_ref()?;
    if let Some(scope) = window.scope() {
        current_view(persist, scope.session_db_id).await;
    }
    Decider::for_point(
        window.base_llm,
        persist,
        window.ctx.toggles.toggles().decisions,
        &window.ctx.settings.settings(),
        checklist_point::POINT,
    )
    .map(|decider| decider.with_policy(&checklist_point::POLICY))
}

fn subject_of(window: &EvalWindow<'_>) -> DecisionSubject {
    let scope = window.scope();
    DecisionSubject {
        session_id: scope.map(|s| s.session_db_id),
        operator_turn_id: scope.map(|s| s.operator_turn_id),
        request_id: window.target.trigger_request_id,
        ..DecisionSubject::default()
    }
}

fn fold(state: &mut WindowState<'_>, checked: &mut Checked, model: &str, part: Part) {
    let (Some(thread), Some(context)) = (&mut state.thread, &state.verifier_context) else {
        return;
    };
    let seen = thread.seen(checked.asked.record_id, part == Part::Earlier);
    let answers = thread.assessment.answered_to(&checked.checklist);
    thread.assessment.answer(&answers, &seen);
    thread.model = model.to_owned();
    if part == Part::Last {
        checked.checklist = thread.assessment.checklist(
            &context.checklist_criteria,
            checked.checklist.claims_finished,
        );
    }
}

pub async fn earlier_part(
    window: &EvalWindow<'_>,
    state: &mut WindowState<'_>,
    asked: &[Criterion],
) -> bool {
    let decider = decider_for(window).await;
    let (Some(context), Some(decider)) = (&state.verifier_context, decider) else {
        return false;
    };
    let evidence = Evidence {
        part: Part::Earlier,
        trajectory: &context.trajectory_digest,
        turn_end: "",
        earlier_turns: &[],
    };
    let checked = checklist_point::check(&decider, asked, &evidence, subject_of(window)).await;
    let Some(mut checked) = checked else {
        return false;
    };
    checklist_point::mark(&decider, &checked).await;
    fold(state, &mut checked, decider.model(), Part::Earlier);
    true
}

pub async fn run(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    state: &mut WindowState<'_>,
) -> Option<JevChecklist> {
    if steerer.kind != "verifier" {
        return None;
    }
    let context = state.verifier_context.as_ref()?;
    let criteria = &context.checklist_criteria;
    if criteria.is_empty() {
        return None;
    }
    let (asked, judged_until) = match &state.thread {
        Some(thread) => (
            thread.assessment.to_ask(criteria),
            thread.assessment.turn_id,
        ),
        None => (criteria.clone(), None),
    };
    if let Some(thread) = state.thread.as_ref().filter(|_| asked.is_empty()) {
        return Some(JevChecklist {
            decider: None,
            checked: Checked {
                checklist: thread.assessment.checklist(criteria, 0.0),
                asked: Asked::default(),
            },
        });
    }
    let decider = decider_for(window).await?;
    let earlier = match window.scope() {
        Some(s) => {
            checklist_point::earlier_turns(
                decider.persist().pool(),
                s.session_db_id,
                (judged_until.unwrap_or(0), s.operator_turn_id),
            )
            .await
        }
        None => Vec::new(),
    };
    let evidence = Evidence {
        part: Part::Last,
        trajectory: &context.trajectory_digest,
        turn_end: &window.eval_inputs.eval_text,
        earlier_turns: &earlier,
    };
    let mut checked =
        checklist_point::check(&decider, &asked, &evidence, subject_of(window)).await?;
    fold(state, &mut checked, decider.model(), Part::Last);
    Some(JevChecklist {
        decider: Some(decider),
        checked,
    })
}

impl JevChecklist {
    pub fn fires(&self) -> bool {
        self.checked.checklist.fires()
    }

    pub async fn no_fire(&self) -> SteererVerdict {
        if let Some(decider) = &self.decider {
            checklist_point::mark(decider, &self.checked).await;
        }
        self.checked.checklist.verdict()
    }

    pub async fn fire_with(&self, written: &SteererVerdict) -> SteererVerdict {
        if let Some(decider) = &self.decider {
            checklist_point::mark(decider, &self.checked).await;
            checklist_point::label_against_writer(decider, &self.checked, written.fires).await;
        }
        self.checked.checklist.merged(written)
    }
}
