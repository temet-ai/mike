use super::judgement::Abstention;
use super::verdict_call::{VerdictAttempt, attempt_verdict};
use super::{EvalWindow, Exit, StepOutcome, WindowState};
use crate::llm::OpenRouterClient;
use crate::llm::claude::thread::Conversation;
use crate::llm::openrouter::thread_call::Continued;
use crate::steerer::checklist_point::Part;
use crate::steerer::fleet::assessment::conversation::{Binding, Started, Written, prompt_hash};
use crate::steerer::fleet::assessment::fold::Writing;
use crate::steerer::fleet::assessment::messages::{Messages, Scene};
use crate::steerer::fleet::assessment::thread::Thread;
use crate::steerer::fleet::input_budget::{VerifierInputBudget, project_newer_asks};
use crate::steerer::fleet::judge::build_judge_user_message;
use crate::steerer::fleet::session_block::with_session_block;
use crate::steerer::fleet::verifier_judge::VerifierJudgeContext;
use crate::steerer::registry::Steerer;
use crate::steerer::verdict::{SteererVerdict, steerer_verdict_schema};

pub struct Writer<'a> {
    pub llm: &'a OpenRouterClient,
    pub system: &'a str,
    pub session_block: &'a str,
    pub keep_text: bool,
}

pub struct Threading {
    binding: Binding,
    go_on: Result<String, Started>,
}

impl Writer<'_> {
    fn binding(&self, thread: &Thread) -> Option<Binding> {
        if !self.keep_text {
            return None;
        }
        Some(Binding {
            machine: thread.input.claim.executor.machine,
            model: self.llm.conversation_model()?,
            prompt: prompt_hash(self.system, &steerer_verdict_schema()),
            rubric: thread.assessment.rubric.clone(),
        })
    }

    fn messages(
        &self,
        window: &EvalWindow<'_>,
        (context, thread): (&VerifierJudgeContext, Option<&Thread>),
        part: Part,
    ) -> Messages {
        let kept = thread.and_then(|thread| thread.kept.as_ref());
        let asks = project_newer_asks(
            &context.asks,
            kept.and_then(|kept| kept.asks_through),
            context.budget,
        );
        Scene {
            inputs: window.eval_inputs,
            context,
            session_block: self.session_block,
            part,
        }
        .messages(kept.map_or(0, |kept| kept.version), &asks)
    }

    fn threading(
        &self,
        thread: &Thread,
        context: &VerifierJudgeContext,
        message: &str,
    ) -> Option<Threading> {
        let binding = self.binding(thread)?;
        let kept = thread
            .kept
            .as_ref()
            .filter(|_| context.assessment.is_some());
        let go_on = binding
            .may_continue(kept, message, chrono::Utc::now())
            .map(|()| kept.map(|k| k.last.id.clone()).unwrap_or_default());
        Some(Threading { binding, go_on })
    }

    pub fn fold(&self, state: &mut WindowState<'_>, verdict: &SteererVerdict, part: Part) {
        let (Some(thread), Some(context)) = (&mut state.thread, &state.verifier_context) else {
            return;
        };
        let seen = thread.seen(None, part == Part::Earlier);
        let writing = Writing {
            shown: &thread.portion.shown,
            may_add: context.checklist_criteria.is_empty(),
            keep_text: self.keep_text,
        };
        thread.assessment.write(verdict, &seen, &writing);
    }
}

fn keep(thread: &mut Thread, threading: Threading, conversation: Option<Conversation>) {
    let Some(conversation) = conversation else {
        thread.assessment.written = Some(Written::Unsaved);
        return;
    };
    thread.assessment.written = Some(match threading.go_on {
        Err(because) => Written::Started(because),
        Ok(_) if conversation.forked_from.is_some() => Written::Continued,
        Ok(_) => Written::Started(Started::Lost),
    });
    thread.kept = Some(threading.binding.kept(
        conversation,
        thread.assessment.version + 1,
        thread.assessment.through_ask_id,
    ));
}

pub fn verifier_context<'s>(
    steerer: &Steerer,
    state: &'s WindowState<'_>,
) -> Option<&'s VerifierJudgeContext> {
    state
        .verifier_context
        .as_ref()
        .filter(|_| steerer.kind == "verifier")
}

pub fn judge_message(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    state: &WindowState<'_>,
    session_block: &str,
) -> String {
    let context = verifier_context(steerer, state);
    let budget = context.map_or_else(
        || VerifierInputBudget::for_steerer_kind(&window.ctx.settings, &steerer.kind),
        |c| c.budget,
    );
    let message = build_judge_user_message(window.eval_inputs, context, budget);
    with_session_block(message, session_block)
}

pub async fn written_verdict(
    scope: (&EvalWindow<'_>, &Steerer),
    state: &mut WindowState<'_>,
    writer: &Writer<'_>,
    part: Part,
) -> Result<SteererVerdict, Exit> {
    let (window, steerer) = scope;
    let thread = state.thread.as_deref();
    let messages = match verifier_context(steerer, state) {
        Some(context) => writer.messages(window, (context, thread), part),
        None => Messages {
            full: judge_message(window, steerer, state, writer.session_block),
            continued: String::new(),
        },
    };
    let threading = thread
        .zip(verifier_context(steerer, state))
        .and_then(|(thread, context)| writer.threading(thread, context, &messages.continued));
    let continued = threading
        .as_ref()
        .and_then(|threading| threading.go_on.as_ref().ok())
        .map(|conversation| Continued {
            conversation,
            message: &messages.continued,
        });
    let call = super::verdict_call::Call {
        llm: writer.llm,
        system: writer.system,
        full: &messages.full,
        continued,
        saved: threading.is_some(),
    };
    match attempt_verdict(&call, window.target, steerer, state.debounce).await {
        VerdictAttempt::Success(answer) => {
            if let Some(thread) = &mut state.thread {
                thread.model = writer.llm.model().to_owned();
                if let Some(threading) = threading {
                    keep(thread, threading, answer.conversation);
                } else {
                    thread.assessment.written = Some(Written::Unsaved);
                    thread.kept = None;
                }
            }
            Ok(answer.value)
        }
        VerdictAttempt::Refused => {
            state.outcome.refused = true;
            state.outcome.abstain(steerer, Abstention::GovernorRefused);
            Err(Exit::not_judged(
                StepOutcome::StopWindow,
                Abstention::GovernorRefused,
            ))
        }
        VerdictAttempt::Failed => {
            state.outcome.failed = true;
            state.outcome.abstain(steerer, Abstention::LlmCallFailed);
            Err(Exit::not_judged(
                StepOutcome::Continue,
                Abstention::LlmCallFailed,
            ))
        }
    }
}
