use std::fmt::Write as _;

use super::compare::{Candidate, Compared};
use super::dry_run::{DryRun, NoRule};
use super::groups::{Group, Outcome, ReadFind};

impl DryRun {
    pub fn render(&self, whole_finds: bool) -> String {
        let mut out = String::new();
        for (index, group) in self.written.groups.iter().enumerate() {
            let _ = writeln!(
                out,
                "Group {}: {}, {}\n  {}",
                index + 1,
                heading(&group.outcome),
                reach(group),
                group.text
            );
            write_finds(&mut out, &group.finds, whole_finds);
        }
        if !self.written.waiting.is_empty() {
            let _ = writeln!(
                out,
                "Waiting ({}): no lesson says it, and no other session left out the same kind of step.",
                self.written.waiting.len()
            );
            write_finds(&mut out, &self.written.waiting, whole_finds);
        }
        write_reasons(&mut out, "Without a rule", &self.no_rule);
        write_reasons(&mut out, "Not read", &self.failed);
        out.push_str(&self.totals());
        out
    }

    pub fn sources_csv(&self) -> String {
        let mut out = "find,turn,session\n".to_owned();
        for source in &self.sources {
            let _ = writeln!(
                out,
                "{},{},{}",
                source.number, source.turn_id, source.session_id
            );
        }
        out
    }

    fn totals(&self) -> String {
        let groups = &self.written.groups;
        let new = groups
            .iter()
            .filter(|group| group.outcome == Outcome::NewLesson)
            .count();
        format!(
            "Finds: {}. New lessons: {}. Lessons given evidence: {}. Waiting for a repeat: {}. Without a rule: {}. Not read: {}.\nThe model calls cost {:.4} USD. Nothing was written.\n",
            self.finds,
            new,
            groups.len() - new,
            self.written.waiting.len(),
            self.no_rule.len(),
            self.failed.len(),
            self.cost_usd,
        )
    }
}

fn heading(outcome: &Outcome) -> String {
    match outcome {
        Outcome::NewLesson => "NEW LESSON".to_owned(),
        Outcome::EvidenceFor { lesson_id } => format!("EVIDENCE FOR LESSON {lesson_id}"),
    }
}

fn reach(group: &Group) -> String {
    if group.becomes_shared {
        "which becomes shared with every project".to_owned()
    } else if group.shared {
        "shared with every project".to_owned()
    } else {
        format!("in project {} only", group.project_id)
    }
}

fn write_finds(out: &mut String, finds: &[ReadFind], whole: bool) {
    for find in finds {
        let _ = writeln!(
            out,
            "  - find {} in project {}: {}\n    {}",
            find.number, find.project_id, find.rule, find.reason
        );
        for compared in &find.compared {
            write_compared(out, compared);
        }
        if whole {
            for line in find.missing.lines() {
                let _ = writeln!(out, "    | {line}");
            }
        }
    }
    out.push('\n');
}

fn write_compared(out: &mut String, compared: &Compared) {
    let _ = writeln!(
        out,
        "    {:.2} {} {}: {}\n         {}",
        compared.distance,
        if compared.same { "same   " } else { "refused" },
        named(compared.candidate),
        compared.text,
        compared.reason
    );
}

fn named(candidate: Candidate) -> String {
    match candidate {
        Candidate::Find(number) => format!("find {number}"),
        Candidate::Lesson(lesson_id) => format!("lesson {lesson_id}"),
        Candidate::NewLessonOfGroup(group) => format!("the new lesson of group {group}"),
    }
}

fn write_reasons(out: &mut String, heading: &str, finds: &[NoRule]) {
    if finds.is_empty() {
        return;
    }
    let _ = writeln!(out, "{heading} ({}):", finds.len());
    for find in finds {
        let _ = writeln!(out, "  - find {}: {}", find.number, find.reason);
    }
    out.push('\n');
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
