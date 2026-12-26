use super::spawn_local_answers;
use super::worker::WORKER;
use crate::local_judge::LocalAnswerSettings;
use crate::parts::{FromRef, Job, Part, PartSettings as _};
use crate::state::AppState;

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        settings: LocalAnswerSettings::declared(),
        jobs: vec![Job::new(&[WORKER], spawn_local_answers)],
        ..Part::named("local_answers")
    }
}
