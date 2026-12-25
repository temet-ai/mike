pub mod caller;
pub mod changes;
pub mod diff;
pub mod diff_git;
#[cfg(test)]
pub mod diff_tests;
pub mod feed;
pub mod lines;
pub mod mentions;
pub mod mine;
#[cfg(test)]
mod own_history_tests;
pub mod remote;
#[cfg(test)]
pub mod remote_tests;
#[cfg(test)]
mod since_commit_tests;
#[cfg(test)]
mod since_time_tests;
pub mod standing;
pub mod tail;
pub mod whose;

#[cfg(test)]
mod tests;

pub use caller::{AnswerError, Caller};
pub use changes::{ChangesAnswer, Scope, Since, changes};
pub use feed::{FEED_LINES, FeedAnswer, feed};
pub use lines::{ChangeLine, how, short};
pub use mine::{CheckAfterLastChange, CheckVerdict, MineAnswer, check_after_last_change, mine};
pub use standing::{OtherSession, StandingAnswer, standing};
pub use tail::{tail, task_lines};
pub use whose::{WhoseAnswer, whose};

pub use diff::{DEFAULT_DIFF_LINES, MAX_DIFF_LINES, commit_diff, own_diff, path_diff};

pub use mentions::{MentionFacts, mentioned_facts};
