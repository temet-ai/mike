use serde::Serialize;

use super::ReplayItem;
use super::as_of::{AsOfInputs, assemble_from_nothing};
use super::run::ReplaySteerer;
use super::thread::Walk;
use super::thread_report::ThreadReport;
use super::visits::Visit;
use crate::llm::OpenRouterClient;
use crate::llm::claude::thread::Conversation;
use crate::llm::openrouter::thread_call::Continued;
use crate::steerer::checklist_point::Part;
use crate::steerer::fleet::assessment::fold::Writing;
use crate::steerer::fleet::assessment::messages::{Messages, Scene};
use crate::steerer::fleet::assessment::reading::Portion;
use crate::steerer::fleet::input_budget::{VerifierInputBudget, project_newer_asks};
use crate::steerer::fleet::judge::apply_evidence_gate;
use crate::steerer::verdict::{SteererVerdict, steerer_verdict_schema};

type Failed = Box<dyn std::error::Error + Send + Sync>;

pub struct WrittenReplay<'a> {
    pub steerer: &'a ReplaySteerer,
    pub writer: &'a OpenRouterClient,
    pub budget: VerifierInputBudget,
}

#[derive(Debug, Serialize)]
pub struct Compared {
    pub session_id: i64,
    pub request_id: i64,
    pub turn_id: i64,
    pub today: SteererVerdict,
    pub saved: SteererVerdict,
    pub continued: SteererVerdict,
    pub forked: bool,
    pub message: String,
}

struct Before {
    conversation: Conversation,
    version: i32,
    asks_through: Option<i64>,
}

pub fn repeats(sessions: &[Vec<Visit>]) -> Vec<(&[Visit], usize, usize)> {
    let mut pairs: Vec<(&[Visit], usize, usize)> = Vec::new();
    for visits in sessions {
        let written: Vec<usize> = (0..visits.len())
            .filter(|i| visits[*i].written().is_some())
            .collect();
        pairs.extend(
            written
                .windows(2)
                .map(|pair| (visits.as_slice(), pair[0], pair[1])),
        );
    }
    pairs.sort_by_key(|(visits, _, at)| std::cmp::Reverse(visits[*at].request_id));
    pairs
}

impl WrittenReplay<'_> {
    async fn inputs(&self, walk: &Walk<'_>, visit: &Visit) -> Result<AsOfInputs, Failed> {
        let item = ReplayItem {
            turn_id: visit.turn_id,
            trigger_request_id: visit.request_id,
        };
        Ok(assemble_from_nothing(walk.db, &item, self.steerer, self.budget).await?)
    }

    async fn arrive(
        &self,
        walk: &mut Walk<'_>,
        visit: &Visit,
        inputs: &mut AsOfInputs,
        before: Option<&Before>,
    ) -> Result<(Portion, Messages), Failed> {
        let judged = walk.judged(visit).await?;
        walk.open(visit, &[], &judged).await?;
        let mut portion = walk.portion(visit, &judged).await?;
        while portion.more {
            portion = walk.portion(visit, &judged).await?;
        }
        inputs.context.trajectory_digest.clone_from(&portion.text);
        if walk.assessment.version > 0 && walk.assessment.shows_items() {
            inputs.context.assessment = Some(walk.assessment.block());
            inputs.context.session_action_list.clear();
        }
        let asks = project_newer_asks(
            &inputs.context.asks,
            before.and_then(|b| b.asks_through),
            self.budget,
        );
        let messages = Scene {
            inputs: &inputs.eval_inputs,
            context: &inputs.context,
            session_block: &inputs.session_block,
            part: Part::Last,
        }
        .messages(before.map_or(0, |b| b.version), &asks);
        Ok((portion, messages))
    }

    async fn ask(
        &self,
        full: &str,
        continued: Option<Continued<'_>>,
    ) -> Result<(SteererVerdict, Option<Conversation>), Failed> {
        let schema = steerer_verdict_schema();
        let answer = self
            .writer
            .verdict_in_thread::<SteererVerdict>(&self.steerer.system, full, continued, &schema)
            .await?;
        let mut verdict = answer.value;
        apply_evidence_gate(&mut verdict);
        Ok((verdict, answer.conversation))
    }

    fn fold(walk: &mut Walk<'_>, visit: &Visit, verdict: &SteererVerdict, portion: &Portion) {
        let writing = Writing {
            shown: &portion.shown,
            may_add: true,
            keep_text: true,
        };
        walk.assessment
            .write(verdict, &Walk::seen(visit, false), &writing);
        walk.close(visit);
    }

    pub async fn compare(
        &self,
        walk: &mut Walk<'_>,
        (visits, first, second): (&[Visit], usize, usize),
    ) -> Result<Compared, Failed> {
        let mut unused = ThreadReport::default();
        for visit in &visits[..first] {
            walk.visit(visit, &mut unused).await?;
        }
        let mut inputs = self.inputs(walk, &visits[first]).await?;
        let (portion, messages) = self.arrive(walk, &visits[first], &mut inputs, None).await?;
        let (verdict, conversation) = self.ask(&messages.full, None).await?;
        Self::fold(walk, &visits[first], &verdict, &portion);
        let before = Before {
            conversation: conversation.ok_or("the first answer was not kept")?,
            version: walk.assessment.version,
            asks_through: walk.assessment.through_ask_id,
        };
        for visit in &visits[first + 1..second] {
            walk.visit(visit, &mut unused).await?;
        }
        let visit = &visits[second];
        let mut inputs = self.inputs(walk, visit).await?;
        let message = inputs.user_message.clone();
        let (_, messages) = self.arrive(walk, visit, &mut inputs, Some(&before)).await?;
        let (today, _) = self.ask(&message, None).await?;
        let (saved, _) = self.ask(&messages.full, None).await?;
        let goes_on = Continued {
            conversation: &before.conversation.id,
            message: &messages.continued,
        };
        let (continued, forked) = self.ask(&messages.full, Some(goes_on)).await?;
        Ok(Compared {
            session_id: visit.session_id,
            request_id: visit.request_id,
            turn_id: visit.turn_id,
            today,
            saved,
            continued,
            forked: forked.is_some_and(|c| c.forked_from.is_some()),
            message,
        })
    }
}
