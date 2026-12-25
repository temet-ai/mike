use std::collections::{BTreeSet, HashMap};

use super::assessment::{Decision, Finding, LessonEntry};
use super::evidence::Lesson;
use super::prompt::{Answer, Input, LessonAnswer, QuestionAnswer, Request};
use super::questions::{MAX_EVIDENCE, MAX_OPENED, QUESTION_CHARS, WAITS_FOR_CHARS};
use super::text::shortened;
use crate::lesson_proposer::shape_rewrite::accepted_rules;

const MAX_REWORDED: usize = 2;
const MAX_NEW_FINDINGS: usize = 5;
const ENOUGH_REWORDED: &str = "two were reworded in this review";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewording {
    pub lesson: Lesson,
    pub text: String,
    pub reason: String,
    pub evidence: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakenOut {
    pub lesson: Lesson,
    pub evidence: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewQuestion {
    pub lesson_id: i64,
    pub revision: i32,
    pub question: String,
    pub waits_for: String,
    pub evidence: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub question: i64,
    pub answer: String,
    pub evidence: Vec<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decided {
    pub entries: Vec<LessonEntry>,
    pub rewordings: Vec<Rewording>,
    pub taken_out: Vec<TakenOut>,
    pub opened: Vec<NewQuestion>,
    pub settled: Vec<Settled>,
    pub standing: Vec<i64>,
    pub findings: Vec<Finding>,
    pub dropped: usize,
}

pub fn entry(lesson: &Lesson, decision: Decision, evidence: &[i64]) -> LessonEntry {
    LessonEntry {
        id: lesson.id,
        revision: lesson.revision,
        version: 0,
        decision,
        counts: lesson.counts,
        evidence: Vec::new(),
        replacement: None,
        note: None,
        prompt_only: false,
    }
    .supported_by(evidence)
}

pub fn refused(lesson: i64, text: &str, why: &str) -> Finding {
    Finding::new(
        &format!("L{lesson} should be reworded, and a review may not: {why}"),
        &format!("Proposed: {text}"),
    )
}

pub fn stays_in_rules_file(lesson: i64, why: &str) -> Finding {
    Finding::new(
        &format!("L{lesson} should leave the rules file, and a review may not: {why}"),
        "",
    )
}

struct Reading<'a> {
    input: &'a Input,
    request: &'a Request,
    items: BTreeSet<i64>,
    decided: Decided,
    seen: BTreeSet<i64>,
}

pub fn decide(answer: Answer, input: &Input, request: &Request) -> Decided {
    let in_batch = input.material.verdicts[..request.batch.verdicts]
        .iter()
        .map(|v| v.item_id);
    let in_questions = request
        .questions
        .shown
        .iter()
        .flat_map(|q| q.evidence.iter().copied());
    let mut reading = Reading {
        input,
        request,
        items: in_batch.chain(in_questions).collect(),
        decided: Decided::default(),
        seen: BTreeSet::new(),
    };
    reading.standing(&answer.standing);
    for settled in answer.answered {
        reading.settle(settled);
    }
    for lesson in answer.lessons {
        reading.lesson(lesson);
    }
    for finding in answer.findings.iter().take(MAX_NEW_FINDINGS) {
        if !finding.point.trim().is_empty() {
            let finding = Finding::new(&finding.point, &finding.detail);
            reading.decided.findings.push(finding);
        }
    }
    reading.decided
}

impl Reading<'_> {
    fn known(&mut self, evidence: &[i64]) -> Vec<i64> {
        let mut known: Vec<i64> = Vec::new();
        for id in evidence {
            if !self.items.contains(id) {
                self.decided.dropped += 1;
            } else if !known.contains(id) {
                known.push(*id);
            }
        }
        known.truncate(MAX_EVIDENCE);
        known
    }

    fn standing(&mut self, names: &[String]) {
        let merged: HashMap<&str, &Finding> = self
            .request
            .merged
            .findings
            .iter()
            .map(|shown| (shown.key.as_str(), &shown.finding))
            .collect();
        for name in names.iter().collect::<BTreeSet<_>>() {
            let own = name
                .strip_prefix('F')
                .and_then(|id| id.parse::<i64>().ok())
                .filter(|id| self.input.last.findings.iter().any(|f| f.id == *id));
            if let Some(id) = own {
                self.decided.standing.push(id);
            } else if let Some(finding) = merged.get(name.as_str()) {
                self.decided.findings.push((*finding).clone());
            } else {
                self.decided.dropped += 1;
            }
        }
    }

    fn settle(&mut self, answer: QuestionAnswer) {
        let evidence = self.known(&answer.evidence);
        let shown = self
            .request
            .questions
            .shown
            .iter()
            .any(|q| q.id == answer.question);
        let twice = self
            .decided
            .settled
            .iter()
            .any(|s| s.question == answer.question);
        if !shown || twice || evidence.is_empty() {
            self.decided.dropped += 1;
            return;
        }
        self.decided.settled.push(Settled {
            question: answer.question,
            answer: shortened(&answer.answer, QUESTION_CHARS),
            evidence,
        });
    }

    fn lesson(&mut self, answer: LessonAnswer) {
        let evidence = self.known(&answer.evidence);
        let lesson = self
            .request
            .batch
            .open
            .get(&answer.lesson)
            .and_then(|id| self.input.material.lessons.get(id));
        let Some(lesson) = lesson.filter(|_| self.seen.insert(answer.lesson)) else {
            self.decided.dropped += 1;
            return;
        };
        match answer.decision {
            Decision::Keep => {
                let kept = entry(lesson, Decision::Keep, &evidence);
                self.decided.entries.push(kept);
            }
            Decision::Watch => {
                self.open_question(lesson, &answer, &evidence);
                let watched = entry(lesson, Decision::Watch, &evidence);
                self.decided.entries.push(watched);
            }
            Decision::Reword if lesson.in_rules_file => self.take_out(lesson, evidence),
            Decision::Reword => self.reword(lesson, &answer, evidence),
        }
    }

    fn open_question(&mut self, lesson: &Lesson, answer: &LessonAnswer, evidence: &[i64]) {
        let has_one = self
            .input
            .questions
            .iter()
            .any(|q| q.lesson_id == lesson.id);
        let question = shortened(&answer.question, QUESTION_CHARS);
        if question.is_empty() || has_one || self.decided.opened.len() >= MAX_OPENED {
            return;
        }
        self.decided.opened.push(NewQuestion {
            lesson_id: lesson.id,
            revision: lesson.revision,
            question,
            waits_for: shortened(&answer.waits_for, WAITS_FOR_CHARS),
            evidence: evidence.to_vec(),
        });
    }

    fn take_out(&mut self, lesson: &Lesson, evidence: Vec<i64>) {
        match lesson.may_leave_rules_file() {
            Ok(()) => self.decided.taken_out.push(TakenOut {
                lesson: lesson.clone(),
                evidence,
            }),
            Err(why) => {
                let kept = entry(lesson, Decision::Keep, &evidence);
                self.decided.entries.push(kept);
                let finding = stays_in_rules_file(lesson.id, why);
                self.decided.findings.push(finding);
            }
        }
    }

    fn reword(&mut self, lesson: &Lesson, answer: &LessonAnswer, evidence: Vec<i64>) {
        match self.one_rule(lesson, &answer.text) {
            Ok(text) => self.decided.rewordings.push(Rewording {
                lesson: lesson.clone(),
                text,
                reason: shortened(&answer.reason, QUESTION_CHARS),
                evidence,
            }),
            Err(why) => {
                let decision = if why == ENOUGH_REWORDED {
                    Decision::Watch
                } else {
                    Decision::Keep
                };
                self.decided
                    .entries
                    .push(entry(lesson, decision, &evidence));
                let finding = refused(lesson.id, &answer.text, &why);
                self.decided.findings.push(finding);
            }
        }
    }

    fn one_rule(&self, lesson: &Lesson, text: &str) -> Result<String, String> {
        lesson.may_be_reworded()?;
        if self.decided.rewordings.len() >= MAX_REWORDED {
            return Err(ENOUGH_REWORDED.to_owned());
        }
        if text.trim() == lesson.text.trim() {
            return Err("the proposed text is the same".to_owned());
        }
        let rules = accepted_rules(&[text.to_owned()], self.input.max_chars)
            .map_err(|_| "the proposed text is not a short rule".to_owned())?;
        match <[String; 1]>::try_from(rules) {
            Ok([rule]) => Ok(rule),
            Err(_) => Err("no text was proposed".to_owned()),
        }
    }
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
