pub mod capture;
mod error;
mod events;
pub mod exchange;
pub mod injection;
pub mod interactive;
mod model;
mod observation;
pub mod observe;
mod options;
mod policy;
pub mod queue;
pub mod responses;
pub mod responses_body;
mod rpc;
mod rpc_frame;
mod seat;
pub mod setup;

pub use error::CodexError;
pub use observation::{
    ItemUpdate, NotificationObservation, SessionPhase, SessionUpdate, ThreadUsage,
    observe_notification,
};
pub use options::{McpBinding, SeatOptions};
pub use policy::{ApprovalPolicy, SandboxMode, ThreadPolicy};
pub use seat::CodexSeat;
#[cfg(any(test, feature = "test-seams"))]
pub use seat::TurnOutcome;

#[cfg(test)]
mod protocol_tests;
#[cfg(test)]
mod seat_tests;
#[cfg(test)]
mod test_support;
