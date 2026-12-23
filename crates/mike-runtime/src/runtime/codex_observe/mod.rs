pub mod home;
pub mod identity;
pub mod ingest;
pub mod session;
mod spawn;
#[cfg(test)]
mod spawn_tests;
#[cfg(any(test, feature = "test-seams"))]
pub use home::resolve_bound_session;

pub const SUPPORTED_CODEX_VERSIONS: [&str; 1] = ["0.167.1"];
