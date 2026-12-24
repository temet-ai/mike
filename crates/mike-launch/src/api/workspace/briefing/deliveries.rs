use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::peers::{DeliveredRoster, RosterDelivery, current_roster, next_roster_delivery};
use crate::api::workspace::roster::RosterEntryDto;
use crate::state_store::{MemoKind, MemoView, Read};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeliveryRecord {
    roster: DeliveredRoster,
    awaiting_client: bool,
}

static DELIVERED: MemoView<DeliveryRecord> = MemoView::new(MemoKind::RosterDelivered);

const SUBKEY: &str = "";

fn put(session_id: &str, record: DeliveryRecord) {
    DELIVERED.put(session_id, SUBKEY, record, None);
}

#[derive(Debug, Default)]
pub struct RosterDeliveries;

impl RosterDeliveries {
    pub fn state_unknown(&self, session_id: &str) -> bool {
        DELIVERED.get(session_id, SUBKEY).is_unknown()
    }

    pub fn next_for_client(
        &self,
        session_id: &str,
        held: Option<bool>,
        roster: &[RosterEntryDto],
        now: DateTime<Utc>,
    ) -> RosterDelivery {
        let Some(previous) = self.reconciled(session_id, held, roster, now) else {
            return RosterDelivery::Unchanged;
        };
        let delivery = next_roster_delivery(previous.as_ref().map(|r| &r.roster), roster, now);
        if let Some(update) = delivery.update() {
            let awaiting_client = delivery.is_full() || previous.is_some_and(|r| r.awaiting_client);
            put(
                session_id,
                DeliveryRecord {
                    roster: update.delivered.clone(),
                    awaiting_client,
                },
            );
        }
        delivery
    }

    pub fn next_for_proxy(
        &self,
        session_id: &str,
        held: Option<bool>,
        roster: &[RosterEntryDto],
        now: DateTime<Utc>,
    ) -> RosterDelivery {
        let Some(record) = self.reconciled(session_id, held, roster, now) else {
            return RosterDelivery::Unchanged;
        };
        let previous = match record {
            Some(record) if held == Some(true) || !record.awaiting_client => {
                if record.awaiting_client {
                    put(
                        session_id,
                        DeliveryRecord {
                            roster: record.roster.clone(),
                            awaiting_client: false,
                        },
                    );
                }
                Some(record.roster)
            }
            _ => None,
        };
        next_roster_delivery(previous.as_ref(), roster, now)
    }

    fn reconciled(
        &self,
        session_id: &str,
        held: Option<bool>,
        roster: &[RosterEntryDto],
        now: DateTime<Utc>,
    ) -> Option<Option<DeliveryRecord>> {
        let Read::Known(record) = DELIVERED.get(session_id, SUBKEY) else {
            return None;
        };
        let record = record.map(|r| r.as_ref().clone());
        Some(match (record, held) {
            (Some(_), Some(false)) => {
                DELIVERED.delete(session_id, SUBKEY);
                None
            }
            (None, Some(true)) => {
                let seeded = DeliveryRecord {
                    roster: current_roster(roster, now),
                    awaiting_client: false,
                };
                put(session_id, seeded.clone());
                Some(seeded)
            }
            (record, _) => record,
        })
    }

    pub fn record_proxy_delivery(&self, session_id: &str, delivered: DeliveredRoster) {
        put(
            session_id,
            DeliveryRecord {
                roster: delivered,
                awaiting_client: false,
            },
        );
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn has_delivered(&self, session_id: &str) -> bool {
        matches!(DELIVERED.get(session_id, SUBKEY), Read::Known(Some(_)))
    }
}

#[cfg(test)]
#[path = "deliveries_tests.rs"]
mod deliveries_tests;

#[cfg(test)]
#[path = "deliveries_state_memos_tests.rs"]
mod state_memos;
