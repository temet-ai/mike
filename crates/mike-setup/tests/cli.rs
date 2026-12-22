mod config {
    pub use mike_setup::config::write;
}
#[path = "../src/tui/input.rs"]
mod setup_input;
#[path = "../src/setup/persistence.rs"]
mod setup_persistence;

#[path = "cli/lifecycle_contracts.rs"]
mod lifecycle_contracts;
