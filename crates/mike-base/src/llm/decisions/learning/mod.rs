pub mod answer;
pub mod benchmark;
pub mod beside;
mod bound;
pub mod calibration;
pub mod case;
mod census;
#[cfg(test)]
mod census_tests;
pub mod compare;
pub mod cutoffs;
pub mod cycle;
pub mod descent;
pub(crate) mod dialogue;
mod dialogue_fit;
pub mod draw;
pub mod evidence_store;
pub mod example;
pub mod example_store;
pub mod features;
pub mod figures;
pub mod fit;
pub mod floor;
pub mod hydrate;
pub mod in_use;
#[cfg(test)]
mod live_proof_db_tests;
pub mod model;
mod ngram_fit;
pub mod observations;
pub mod offered;
pub mod only_compared;
pub mod policy;
mod population;
#[cfg(test)]
mod population_db_tests;
mod population_fit;
pub mod reading;
pub mod replay;
pub mod run_store;
pub mod served;
pub mod simple;
mod speed;
pub mod split;
pub mod study;
pub mod text;
mod word_penalty;

#[cfg(test)]
mod answer_tests;
#[cfg(test)]
mod benchmark_db_tests;
#[cfg(test)]
mod benchmark_tests;
#[cfg(test)]
mod beside_db_tests;
#[cfg(test)]
mod beside_tests;
#[cfg(test)]
mod calibration_tests;
#[cfg(test)]
mod cycle_db_tests;
#[cfg(test)]
mod example_store_tests;
#[cfg(test)]
mod example_tests;
#[cfg(test)]
mod features_tests;
#[cfg(test)]
mod in_use_db_tests;
#[cfg(test)]
mod in_use_tests;
#[cfg(test)]
pub(super) mod made_up_cases;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod offered_tests;
#[cfg(test)]
mod reading_tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod standing_db_tests;
#[cfg(test)]
mod study_tests;
#[cfg(test)]
mod text_db_tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod text_world;

#[cfg(test)]
use answer::predict;
pub use answer::{Learned, answer, answers_all, chances};
pub use cycle::{Step, Terms, learn_from_new_evidence, put_in_force_by_hand};
pub use example::{ExampleKey, NewExample, SyncScope, Synced, axis_of};
pub use example_store::{upsert_examples, withdraw_examples};
pub use features::{features_of, stripped, words_of};
pub use served::version;
pub use text::{digest_of, made_from, origin_read, origin_there};
