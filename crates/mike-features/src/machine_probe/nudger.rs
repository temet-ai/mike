use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::machine_state::{Capability, CapabilityRow, NUDGE_FLOOR_SECS, PROBE_PERIOD_SECS};

const FLOOR: Duration = Duration::from_secs(NUDGE_FLOOR_SECS);
const CEILING: Duration = Duration::from_secs(PROBE_PERIOD_SECS);

struct Gate {
    last: Instant,
    gap: Duration,
    failing: bool,
}

#[derive(Default)]
pub struct Nudger {
    gates: HashMap<Capability, Gate>,
}

impl Nudger {
    pub fn admit(
        &mut self,
        wanted: impl IntoIterator<Item = Capability>,
        now: Instant,
    ) -> Vec<Capability> {
        let mut admitted = Vec::new();
        for capability in wanted {
            if admitted.contains(&capability) {
                continue;
            }
            let opened = match self.gates.get_mut(&capability) {
                Some(gate) if now.saturating_duration_since(gate.last) < gate.gap => false,
                Some(gate) => {
                    gate.last = now;
                    true
                }
                None => {
                    self.gates.insert(
                        capability,
                        Gate {
                            last: now,
                            gap: FLOOR,
                            failing: false,
                        },
                    );
                    true
                }
            };
            if opened {
                admitted.push(capability);
            }
        }
        admitted
    }

    pub fn observe(&mut self, rows: &[CapabilityRow]) {
        for row in rows {
            let Some(gate) = self.gates.get_mut(&row.capability) else {
                continue;
            };
            if row.ok {
                gate.gap = FLOOR;
                gate.failing = false;
                continue;
            }
            if gate.failing {
                gate.gap = (gate.gap * 2).min(CEILING);
            }
            gate.failing = true;
        }
    }

    pub fn gap(&self, capability: Capability) -> Option<Duration> {
        self.gates.get(&capability).map(|gate| gate.gap)
    }
}
