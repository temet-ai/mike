pub mod hours;
pub mod open;
pub mod record;
pub mod result;
pub mod spec;

pub use hours::{find, find_or_open};
pub use open::{SeedFuture, declined, record, record_seeded};
pub use record::{Ran, WorkerRecord};
pub use result::RunResult;
pub use spec::{
    Cadence, DueReason, Refusal, SeedFn, Skip, Trigger, WorkerSpec, due_every, due_window_once,
};

#[cfg(test)]
mod alive_db_tests;
#[cfg(test)]
mod alive_tests;
#[cfg(test)]
mod db_tests;
#[cfg(test)]
mod failing_db_tests;
#[cfg(test)]
mod idle_db_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod record_tests;
#[cfg(test)]
mod result_tests;
