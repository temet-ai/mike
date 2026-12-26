use super::assessment::{Decision, Finding, LessonEntry};
use super::decide::entry;
use super::evidence::Verdict;
use super::lesson::Lesson;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    pub lesson: Lesson,
    pub same_rule: Option<Lesson>,
    pub evidence: Vec<i64>,
}

impl Withdrawal {
    pub fn lessons(&self) -> impl Iterator<Item = &Lesson> {
        std::iter::once(&self.lesson).chain(&self.same_rule)
    }

    pub fn still_allowed(&self, now: &[Lesson]) -> Result<Vec<i64>, &'static str> {
        let current = |shown: &Lesson| {
            now.iter()
                .find(|lesson| lesson.id == shown.id && lesson.revision == shown.revision)
        };
        let lesson = current(&self.lesson).ok_or("its text changed meanwhile")?;
        lesson.may_be_withdrawn()?;
        let same_rule = self
            .same_rule
            .as_ref()
            .and_then(current)
            .filter(|other| other.may_be_withdrawn_with(lesson).is_ok());
        Ok(std::iter::once(lesson)
            .chain(same_rule)
            .map(|lesson| lesson.id)
            .collect())
    }

    pub fn entries(&self, withdrawn: &[i64]) -> Vec<LessonEntry> {
        self.lessons()
            .map(|lesson| {
                if withdrawn.contains(&lesson.id) {
                    // Old readers of the shared assessment know watch and its note.
                    entry(lesson, Decision::Watch, &self.evidence).noted("withdrawn from delivery")
                } else {
                    entry(lesson, Decision::Watch, &self.evidence)
                }
            })
            .collect()
    }
}

pub fn not_withdrawn(lesson: i64, why: &str) -> Finding {
    Finding::new(
        &format!("L{lesson} should be withdrawn, and a review may not: {why}"),
        "",
    )
}

pub fn stays_in_use(lesson: &Lesson, dispute: &Verdict) -> Finding {
    let why = lesson
        .may_be_withdrawn()
        .err()
        .map_or_else(String::new, |why| format!(": {why}"));
    let said = if dispute.quote.trim().is_empty() {
        &dispute.rationale
    } else {
        &dispute.quote
    };
    Finding::new(
        &format!(
            "L{} stays in use although the operator corrected a session that followed it{why}",
            lesson.id
        ),
        &format!("Verdict {}: {said}", dispute.item_id),
    )
}

pub fn still_said(lesson: i64, places: &[String]) -> Finding {
    Finding::new(
        &format!("L{lesson} is withdrawn, and its rule still stands elsewhere"),
        &places.join("; "),
    )
}

#[cfg(test)]
#[path = "withdraw_tests.rs"]
mod tests;
