use super::worker::{WORKER, spawn_lesson_receipts};
use crate::parts::{FromRef, Job, Part};
use crate::state::AppState;

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        jobs: vec![Job::new(&[WORKER], spawn_lesson_receipts)],
        ..Part::named("lesson_receipts")
    }
}
