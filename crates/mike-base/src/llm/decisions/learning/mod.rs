pub mod example;
pub mod example_store;
pub mod features;
pub mod gather;
pub mod hydrate;
pub mod observations;
pub mod reading;
pub mod text;
pub mod told;
pub mod training_set;

#[cfg(test)]
mod example_store_tests;
#[cfg(test)]
mod example_tests;
#[cfg(test)]
mod features_tests;
#[cfg(test)]
mod standing_db_tests;
#[cfg(test)]
mod text_db_tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod text_world;

pub use example::{ExampleKey, NewExample, SyncScope, Synced, axis_of};
pub use example_store::{upsert_examples, withdraw_examples};
pub use features::{features_of, words_of};
pub use text::{digest_of, made_from, origin_read, origin_there};
