mod budget;
mod continuing;
mod opening;
mod portions;

use super::fold::{Opening, Seen};
use super::{Assessment, Source};
use crate::steerer::checklist_point::{Checklist, Criterion, Item as Answer, Status};

fn goal(text: &str) -> Criterion {
    Criterion {
        text: text.to_owned(),
        inferred: false,
        context: None,
        so_far: None,
    }
}

fn opening(input: i64, rubric: &str) -> Opening<'_> {
    Opening {
        input,
        rubric,
        corrected_by: None,
        newest_ask: None,
    }
}

fn seen(input: i64, earlier_part: bool) -> Seen {
    Seen {
        input,
        turn_id: Some(input),
        request_id: input * 10,
        source: Source::Decision(input),
        earlier_part,
    }
}

fn checklist(asked: &[Criterion], answers: &[(Status, f64)]) -> Checklist {
    Checklist {
        items: asked
            .iter()
            .zip(answers)
            .map(|(criterion, (status, probability))| Answer {
                criterion: criterion.text.clone(),
                inferred: criterion.inferred,
                rule: criterion.is_rule(),
                status: *status,
                probability: *probability,
            })
            .collect(),
        claims_finished: 0.9,
    }
}

impl Assessment {
    fn visit(
        &mut self,
        criteria: &[Criterion],
        opening: &Opening<'_>,
        answers: &[(Status, f64)],
    ) -> Vec<Criterion> {
        self.open(criteria, opening);
        let asked = self.to_ask(criteria);
        self.reply(&asked, answers, &seen(opening.input, false));
        self.version += 1;
        asked
    }

    fn reply(&mut self, asked: &[Criterion], answers: &[(Status, f64)], seen: &Seen) {
        let answers = self.answered_to(&checklist(asked, answers));
        self.answer(&answers, seen);
    }
}

fn texts(criteria: &[Criterion]) -> Vec<&str> {
    criteria.iter().map(|c| c.text.as_str()).collect()
}
