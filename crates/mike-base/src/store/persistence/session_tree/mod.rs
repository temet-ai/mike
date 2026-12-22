pub mod admit;
pub mod place;

pub use admit::{Admission, SightedVia, Sighting, admit};
pub use place::{RequestPlace, SessionPlace, SessionRef, place_admitted};

#[cfg(test)]
#[path = "admit_db_tests.rs"]
mod admit_db_tests;

#[cfg(test)]
#[path = "first_sight_db_tests.rs"]
mod first_sight_db_tests;

#[cfg(test)]
#[path = "shape_db_tests.rs"]
mod shape_db_tests;

#[cfg(test)]
#[path = "place_db_tests.rs"]
mod place_db_tests;

#[cfg(any(test, feature = "test-seams"))]
#[path = "tree_test_fixture.rs"]
pub mod tree_fixture;

#[cfg(test)]
#[path = "shape_migration_tests.rs"]
mod shape_migration_tests;
