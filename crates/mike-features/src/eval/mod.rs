pub mod bundles;
pub mod fleet;
pub mod gate;
#[cfg(test)]
pub mod gate_tests;
pub mod labels;
pub mod left_out;
pub mod rejudge;
pub mod run;
pub mod score;
pub mod session_end;

use crate::session_state::actors::{PEOPLE, Policy};

pub const POLICY: Policy = Policy::new("eval", PEOPLE).uncounted();
