use super::render::BLOCK_HEADING;
use crate::steerer::checklist_point::Part;
use crate::steerer::fleet::context::EvalInputs;
use crate::steerer::fleet::judge::build_judge_user_message;
use crate::steerer::fleet::session_block::with_session_block;
use crate::steerer::fleet::verifier_judge::VerifierJudgeContext;

pub const SINCE_HEADING: &str = "Trajectory digest (tool calls since the assessment below, causally ordered, no-op runs compressed):";

const JUDGE_THE_BLOCK: &str = "Populate `checklist` with one item per open criterion of the assessment, its text copied word for word without its number. `so far` is your own earlier conclusion: keep it unless the new tool calls or the response change it. Give each item a status (done/partial/not_done) and an evidence pointer (a 'req <id>' / 'tool <id>' citation) from the trajectory digest or from the assessment. Leave `evidence` empty when neither addresses a criterion rather than guessing: a `not_done` claim with no citation is discarded as abstained. Settled criteria are finished and get no item. A criterion marked [inferred] was not stated by the operator, so do not fire on one alone. Base `fires` and `reason` on checklist progress, not on the last message alone: work visibly in flight must not be judged as a false completion claim.";

const ADD_FOR_NEWER_ASKS: &str =
    "Add an item only when an ask newer than the assessment needs a criterion that is not listed.";

const EARLIER_PART: &str = "These tool calls are an earlier part of the work: more calls and the end of the turn follow later. Give a criterion a status only when these calls show it done, or show a rule broken (not_done, with the citation), and leave `evidence` empty otherwise. Return fires=false and an empty nudge.";

pub struct Scene<'a> {
    pub inputs: &'a EvalInputs,
    pub context: &'a VerifierJudgeContext,
    pub session_block: &'a str,
    pub part: Part,
}

pub struct Messages {
    pub full: String,
    pub continued: String,
}

pub fn block_instruction(has_criteria: bool) -> String {
    if has_criteria {
        JUDGE_THE_BLOCK.to_owned()
    } else {
        format!("{JUDGE_THE_BLOCK} {ADD_FOR_NEWER_ASKS}")
    }
}

impl Scene<'_> {
    fn full(&self) -> String {
        let budget = self.context.budget;
        if self.part == Part::Last {
            let message = build_judge_user_message(self.inputs, Some(self.context), budget);
            return with_session_block(message, self.session_block);
        }
        let quiet = EvalInputs::default();
        let message = build_judge_user_message(&quiet, Some(self.context), budget);
        format!("{message}\n\n{EARLIER_PART}")
    }

    fn continued(&self, seen_version: i32, newer_asks: &str) -> String {
        let mut parts = vec![format!(
            "This goes on from your last answer, which saw version {seen_version} of the assessment. The block \"{BLOCK_HEADING}\" below is its newest version and replaces what you saw."
        )];
        if !newer_asks.is_empty() {
            parts.push(format!("Asks since then:\n{newer_asks}"));
        }
        if !self.context.trajectory_digest.is_empty() {
            parts.push(format!(
                "{SINCE_HEADING}\n{}",
                self.context.trajectory_digest
            ));
        }
        if let Some(block) = &self.context.assessment {
            parts.push(block.clone());
        }
        parts.push(block_instruction(self.context.has_criteria()));
        if self.part == Part::Earlier {
            parts.push(EARLIER_PART.to_owned());
            return parts.join("\n\n");
        }
        if !self.inputs.eval_text.is_empty() {
            let text = self.context.budget.apply(self.inputs).eval_text;
            parts.push(format!("Assistant response to evaluate:\n{text}"));
        }
        with_session_block(parts.join("\n\n"), self.session_block)
    }

    pub fn messages(&self, seen_version: i32, newer_asks: &str) -> Messages {
        Messages {
            full: self.full(),
            continued: self.continued(seen_version, newer_asks),
        }
    }
}
