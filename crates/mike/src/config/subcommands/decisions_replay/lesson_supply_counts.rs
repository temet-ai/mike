use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Given {
    Yes,
    LeftOut,
    NotAsked(&'static str),
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Used,
    NotApplicable,
    Other,
}

const USED: &str = "used";
const NOT_APPLICABLE: &str = "not_applicable";

impl Verdict {
    pub(super) fn of<'a>(verdicts: impl Iterator<Item = &'a str>) -> Self {
        let verdicts: Vec<&str> = verdicts.collect();
        if verdicts.contains(&USED) {
            Self::Used
        } else if verdicts.iter().all(|verdict| *verdict == NOT_APPLICABLE) {
            Self::NotApplicable
        } else {
            Self::Other
        }
    }

    pub(super) fn is_decided_by(self, verdict: &str) -> bool {
        match self {
            Self::Used => verdict == USED,
            Self::NotApplicable => true,
            Self::Other => false,
        }
    }
}

pub(super) struct Pair {
    pub verdict: Verdict,
    pub given: Vec<Given>,
}

impl Pair {
    fn outcome(&self) -> Given {
        let not_asked = self
            .given
            .iter()
            .find(|given| matches!(given, Given::NotAsked(_)));
        let has = |wanted| self.given.contains(&wanted);
        if self.verdict == Verdict::Used && has(Given::Yes) {
            Given::Yes
        } else if let Some(not_asked) = not_asked {
            *not_asked
        } else if has(Given::Failed) {
            Given::Failed
        } else if has(Given::Yes) {
            Given::Yes
        } else {
            Given::LeftOut
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Row {
    pub total: usize,
    pub given: usize,
    pub left_out: usize,
    pub failed: usize,
    pub not_asked: BTreeMap<&'static str, usize>,
}

impl Row {
    fn of(pairs: &[Pair], verdict: Verdict) -> Self {
        let mut row = Self::default();
        for pair in pairs.iter().filter(|pair| pair.verdict == verdict) {
            row.total += 1;
            match pair.outcome() {
                Given::Yes => row.given += 1,
                Given::LeftOut => row.left_out += 1,
                Given::Failed => row.failed += 1,
                Given::NotAsked(why) => *row.not_asked.entry(why).or_default() += 1,
            }
        }
        row
    }
}

fn share(part: usize, total: usize) -> f64 {
    part as f64 / total.max(1) as f64
}

impl fmt::Display for Row {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let not_asked: usize = self.not_asked.values().sum();
        let answered = self.given + self.left_out;
        write!(
            f,
            "{} in all, {answered} answered, {} left out, {} still given, {} without an answer, {not_asked} could not be asked again",
            self.total, self.left_out, self.given, self.failed
        )?;
        for (why, count) in &self.not_asked {
            write!(f, "; {count}: {why}")?;
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Report {
    pub not_applicable: Row,
    pub used: Row,
    pub others: usize,
    pub stopped: Option<String>,
}

impl Report {
    pub(super) fn of(pairs: &[Pair], stopped: Option<String>) -> Self {
        Self {
            not_applicable: Row::of(pairs, Verdict::NotApplicable),
            used: Row::of(pairs, Verdict::Used),
            others: pairs
                .iter()
                .filter(|pair| pair.verdict == Verdict::Other)
                .count(),
            stopped,
        }
    }

    pub(super) fn left_out_of_not_applicable(&self) -> f64 {
        share(self.not_applicable.left_out, self.not_applicable.total)
    }

    pub(super) fn given_of_used(&self) -> f64 {
        share(self.used.given, self.used.total)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Counted once per lesson and session, lessons that open with a situation:"
        )?;
        writeln!(f, "  not_applicable: {}", self.not_applicable)?;
        writeln!(f, "  used: {}", self.used)?;
        writeln!(f, "  other verdicts, not asked: {}", self.others)?;
        writeln!(
            f,
            "  left out, of all not_applicable: {}/{} = {:.3} (at least 0.500)",
            self.not_applicable.left_out,
            self.not_applicable.total,
            self.left_out_of_not_applicable()
        )?;
        write!(
            f,
            "  still given, of all used: {}/{} = {:.3} (at least 0.800)",
            self.used.given,
            self.used.total,
            self.given_of_used()
        )?;
        if let Some(why) = &self.stopped {
            write!(f, "\n  stopped early: {why}")?;
        }
        Ok(())
    }
}
