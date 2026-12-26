use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::evidence::{Evidence, Step};
use super::private_text::holds_a_private_detail;
use super::refusal::Refusal;
use super::wording::{fit_to_keep, one_line, orders_or_permits};
use crate::lesson_delivery::worked_example::TOPIC;
use crate::lesson_shape::{Shape, assess};
use crate::llm::{CallUsage, LlmError, OpenRouterClient};

const PROMPT: &str = include_str!("draft.md");
const VERIFIED_BY: &str = "Verified by ";
const LIMITS: &str = "Limits: ";
const LONGEST_SLUG: usize = 60;
const FRAME_CHARS: usize = 60;
const SHORTEST_QUOTE: usize = 4;
const PAST_A_GUARD: [&str; 6] = [
    "sudo ",
    "--force",
    "--no-verify",
    "--dangerously",
    "bypassPermissions",
    "dangerouslyDisableSandbox: true",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub worth_keeping: bool,
    pub slug: String,
    pub trigger: String,
    pub method: String,
    pub proof: String,
    pub limits: String,
    pub method_quote: String,
    pub proof_quote: String,
    pub reason: String,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "worth_keeping": {"type": "boolean"},
            "slug": {"type": "string"},
            "trigger": {"type": "string"},
            "method": {"type": "string"},
            "proof": {"type": "string"},
            "limits": {"type": "string"},
            "method_quote": {"type": "string"},
            "proof_quote": {"type": "string"},
            "reason": {"type": "string"},
        },
        "required": ["worth_keeping", "slug", "trigger", "method", "proof", "limits",
                     "method_quote", "proof_quote", "reason"],
    })
}

fn phrase(text: &str) -> String {
    one_line(text).trim_end_matches(['.', ' ']).to_owned()
}

fn without_opening(text: &str, opening: &str) -> String {
    match text.split_at_checked(opening.len()) {
        Some((start, rest)) if start.eq_ignore_ascii_case(opening) => rest.to_owned(),
        _ => text.to_owned(),
    }
}

fn slug(text: &str) -> String {
    let mut slug = String::new();
    for word in text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        if slug.len() + word.len() >= LONGEST_SLUG {
            break;
        }
        if !slug.is_empty() {
            slug.push('-');
        }
        slug.push_str(&word.to_ascii_lowercase());
    }
    slug
}

fn position_of(quote: &str, steps: &[Step], text: impl Fn(&Step) -> Option<&str>) -> Vec<usize> {
    let quote = one_line(quote);
    if quote.chars().count() < SHORTEST_QUOTE {
        return Vec::new();
    }
    steps
        .iter()
        .enumerate()
        .filter(|(_, step)| text(step).is_some_and(|text| one_line(text).contains(&quote)))
        .map(|(index, _)| index)
        .collect()
}

impl Draft {
    pub fn tidied(self) -> Self {
        let trigger = without_opening(&phrase(&self.trigger), "when ");
        let method = without_opening(&phrase(&self.method), "the session ");
        Self {
            slug: slug(&self.slug),
            trigger: trigger.replace(',', ";"),
            method: format!("the session {method}"),
            proof: without_opening(&phrase(&self.proof), VERIFIED_BY),
            limits: without_opening(&phrase(&self.limits), LIMITS),
            ..self
        }
    }

    pub fn topic(&self) -> String {
        format!("{TOPIC}{}", self.slug)
    }

    pub fn text(&self) -> String {
        format!(
            "Previously, when {}, {}. {VERIFIED_BY}{}. {LIMITS}{}.",
            self.trigger, self.method, self.proof, self.limits
        )
    }

    fn unfit(&self, max_chars: usize) -> Option<Refusal> {
        let method = self.method.trim_start_matches("the session").trim();
        let fields = [
            self.slug.as_str(),
            self.trigger.as_str(),
            method,
            self.proof.as_str(),
            self.limits.as_str(),
        ];
        let text = self.text();
        if fields.iter().any(|field| field.is_empty()) {
            return Some(Refusal::FieldMissing);
        }
        if fields
            .iter()
            .any(|field| field.contains(VERIFIED_BY.trim()) || field.contains(LIMITS.trim()))
        {
            return Some(Refusal::FieldsMixedUp);
        }
        if text.chars().count() > max_chars {
            return Some(Refusal::TooLong);
        }
        if fields.iter().any(|field| orders_or_permits(field)) {
            return Some(Refusal::OrderOrPermission);
        }
        if fields.iter().any(|field| holds_a_private_detail(field))
            || assess(&text, None, usize::MAX).shape == Shape::Status
        {
            return Some(Refusal::PrivateDetail);
        }
        None
    }

    fn unproven(&self, steps: &[Step]) -> Option<Refusal> {
        let done = position_of(&self.method_quote, steps, |step| Some(&step.input));
        let Some(first_done) = done.first() else {
            return Some(Refusal::MethodNotShown);
        };
        let past_a_guard = done
            .iter()
            .filter_map(|index| steps.get(*index))
            .any(|step| PAST_A_GUARD.iter().any(|guard| step.input.contains(guard)));
        if past_a_guard {
            return Some(Refusal::PastAGuard);
        }
        let shown = position_of(&self.proof_quote, steps, |step| {
            (!step.failed).then_some(step.output.as_str())
        });
        if shown.iter().any(|index| index >= first_done) {
            return None;
        }
        Some(Refusal::ProofNotShown)
    }

    pub fn verified(self, steps: &[Step], max_chars: usize) -> Result<Self, Refusal> {
        if !self.worth_keeping {
            return Err(Refusal::NotWorthKeeping);
        }
        if let Some(refusal) = self.unfit(max_chars).or_else(|| self.unproven(steps)) {
            return Err(refusal);
        }
        Ok(Self {
            method_quote: String::new(),
            proof_quote: String::new(),
            reason: fit_to_keep(&self.reason),
            ..self
        })
    }
}

pub async fn call(
    llm: &OpenRouterClient,
    evidence: &Evidence,
    max_chars: usize,
) -> Result<(Draft, CallUsage), LlmError> {
    let room = max_chars.saturating_sub(FRAME_CHARS) * 4 / 5;
    let (draft, usage) = llm
        .verdict_with_usage::<Draft>(PROMPT, &evidence.render(room), schema())
        .await?;
    Ok((draft.tidied(), usage))
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
