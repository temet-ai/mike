use chrono::{DateTime, Utc};

const FOLLOW_UPS_OF_REAL_WORK: i64 = 3;
const TEST_WORDS: [&str; 7] = [
    "canary", "check", "drill", "probe", "smoke", "test", "tests",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct ObservedWork {
    pub session_id: i64,
    pub launcher: Option<String>,
    pub client: Option<String>,
    pub driven_by_a_program: bool,
    pub continued: bool,
    pub declared: Option<String>,
    pub commits: i64,
    pub edits: i64,
    pub tool_calls: i64,
    pub operator_prompts: i64,
    pub first_commit_at: Option<DateTime<Utc>>,
    pub third_prompt_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    RealWork,
    DeclaredTest,
}

impl Settled {
    pub fn code(self) -> &'static str {
        match self {
            Self::RealWork => "real_work",
            Self::DeclaredTest => "declared_test",
        }
    }
}

impl ObservedWork {
    pub fn did_real_work(&self) -> bool {
        !self.driven_by_a_program
            && (self.commits > 0 || self.operator_prompts >= FOLLOW_UPS_OF_REAL_WORK)
    }

    pub fn is_a_declared_test(&self) -> bool {
        self.declared.as_deref().is_some_and(|name| {
            name.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| TEST_WORDS.contains(&word.to_ascii_lowercase().as_str()))
        })
    }

    #[cfg(test)]
    pub(super) fn real_since(&self) -> Option<DateTime<Utc>> {
        match (self.first_commit_at, self.third_prompt_at) {
            (Some(commit), Some(prompt)) => Some(commit.min(prompt)),
            (commit, prompt) => commit.or(prompt),
        }
    }
}

pub fn settle(work: &ObservedWork) -> Option<Settled> {
    if work.did_real_work() {
        Some(Settled::RealWork)
    } else if work.is_a_declared_test() {
        Some(Settled::DeclaredTest)
    } else {
        None
    }
}
