use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    Gone,
    NoText,
    ReadsDifferently,
    Unread,
    NoQuestion,
    NotOffered,
}

impl Why {
    fn as_str(self) -> &'static str {
        match self {
            Self::Gone => "came from a row that is gone, changed or left out",
            Self::NoText => "have no text left, and it cannot be built again",
            Self::ReadsDifferently => "came from rows that show another answer now",
            Self::Unread => "came from rows that could not be read now",
            Self::NoQuestion => "answer no question that is asked now",
            Self::NotOffered => "have an answer that is not offered now",
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Tally {
    pub written: usize,
    pub left: BTreeMap<Why, usize>,
}

impl Tally {
    fn left_out(&self) -> usize {
        self.left.values().sum()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Told {
    of: BTreeMap<(String, String), Tally>,
}

impl Told {
    fn of(&mut self, (point, axis): (&str, &str)) -> &mut Tally {
        self.of
            .entry((point.to_owned(), axis.to_owned()))
            .or_default()
    }

    pub(super) fn written(&mut self, question: (&str, &str)) {
        self.of(question).written += 1;
    }

    pub(super) fn left(&mut self, question: (&str, &str), why: Why) {
        *self.of(question).left.entry(why).or_default() += 1;
    }

    pub fn tally(&self, point: &str, axis: &str) -> Tally {
        let question = (point.to_owned(), axis.to_owned());
        self.of.get(&question).cloned().unwrap_or_default()
    }
}

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut all = Tally::default();
        for ((point, axis), tally) in &self.of {
            all.written += tally.written;
            write!(
                f,
                "{point}/{axis}: wrote {} of {}",
                tally.written,
                tally.written + tally.left_out()
            )?;
            for (why, count) in &tally.left {
                *all.left.entry(*why).or_default() += count;
                write!(f, "; {count} {}", why.as_str())?;
            }
            writeln!(f)?;
        }
        write!(
            f,
            "wrote {} of {} examples",
            all.written,
            all.written + all.left_out()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_question_says_how_many_were_left_out_and_why() {
        let mut told = Told::default();
        told.written(("mail_reply_link", "which"));
        for why in [Why::NoText, Why::Gone, Why::NoText] {
            told.left(("log_group", "same"), why);
        }
        assert_eq!(
            told.to_string(),
            "log_group/same: wrote 0 of 3; 1 came from a row that is gone, changed or left out; 2 have no text left, and it cannot be built again\n\
             mail_reply_link/which: wrote 1 of 1\n\
             wrote 1 of 4 examples"
        );
    }
}
