use super::catch_up::CatchUpSettings;
use crate::parts::{Part, PartSettings as _};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
{
    Part {
        settings: CatchUpSettings::declared(),
        ..Part::named("judge_worker")
    }
}
