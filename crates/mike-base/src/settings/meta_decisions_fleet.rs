pub struct FleetPoint {
    pub point: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub const FLEET_POINTS: &[FleetPoint] = &[
    FleetPoint {
        point: "fleet_stop_check",
        label: "Fleet stop check",
        description: "Facts first, then the decision model, decide whether a seat's stop goes through. It is pushed back once, and only for unchecked changes or a missing or failed report.",
    },
    FleetPoint {
        point: "fleet_wake_check",
        label: "Fleet wake check",
        description: "The decision model decides whether a mail or wakeup wakes a seat now or waits for its next turn.",
    },
    FleetPoint {
        point: "fleet_triage",
        label: "Fleet check triage",
        description: "Rules, then the decision model, put a retry, fix-code or fix-environment line in a failed check's receipt.",
    },
    FleetPoint {
        point: "fleet_commit_message",
        label: "Fleet commit message",
        description: "The decision model warns when a fleet_commit message does not match its diff; it never refuses.",
    },
    FleetPoint {
        point: "fleet_effort",
        label: "Fleet effort split",
        description: "The decision model labels request content as work, machinery or waiting where the trigger does not decide it.",
    },
];
