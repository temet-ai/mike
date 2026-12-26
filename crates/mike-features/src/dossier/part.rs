use super::{ask_again, worker};
use crate::parts::{FromRef, Job, Part};
use crate::state::AppState;

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        jobs: vec![Job {
            every_machine: Some(
                "each machine builds the turns it captured; only the holder of the role asks again",
            ),
            ..Job::new(
                &[worker::WORKER, ask_again::WORKER],
                worker::spawn_dossier_builder,
            )
        }],
        ..Part::named("dossier")
    }
}
