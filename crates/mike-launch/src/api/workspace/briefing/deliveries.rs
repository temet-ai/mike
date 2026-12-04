use chrono::{DateTime, Utc};
use dashmap::DashMap;

use super::peers::{DeliveredRoster, RosterDelivery, current_roster, next_roster_delivery};
use crate::api::workspace::roster::RosterEntryDto;

#[derive(Debug, Clone)]
struct DeliveryRecord {
    roster: DeliveredRoster,
    awaiting_client: bool,
}

#[derive(Debug, Default)]
pub struct RosterDeliveries {
    records: DashMap<String, DeliveryRecord>,
}

impl RosterDeliveries {
    pub fn next_for_client(
        &self,
        session_id: &str,
        held: Option<bool>,
        roster: &[RosterEntryDto],
        now: DateTime<Utc>,
    ) -> RosterDelivery {
        let previous = self.reconciled(session_id, held, roster, now);
        let delivery = next_roster_delivery(previous.as_ref().map(|r| &r.roster), roster, now);
        if let Some(update) = delivery.update() {
            let awaiting_client = delivery.is_full() || previous.is_some_and(|r| r.awaiting_client);
            self.records.insert(
                session_id.to_owned(),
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
        let previous = match self.reconciled(session_id, held, roster, now) {
            Some(record) if held == Some(true) || !record.awaiting_client => {
                if let Some(mut stored) = self.records.get_mut(session_id) {
                    stored.awaiting_client = false;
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
    ) -> Option<DeliveryRecord> {
        let record = self.records.get(session_id).map(|r| r.value().clone());
        match (record, held) {
            (Some(_), Some(false)) => {
                self.records.remove(session_id);
                None
            }
            (None, Some(true)) => {
                let seeded = DeliveryRecord {
                    roster: current_roster(roster, now),
                    awaiting_client: false,
                };
                self.records.insert(session_id.to_owned(), seeded.clone());
                Some(seeded)
            }
            (record, _) => record,
        }
    }

    pub fn record_proxy_delivery(&self, session_id: &str, delivered: DeliveredRoster) {
        self.records.insert(
            session_id.to_owned(),
            DeliveryRecord {
                roster: delivered,
                awaiting_client: false,
            },
        );
    }

    pub fn has_delivered(&self, session_id: &str) -> bool {
        self.records.contains_key(session_id)
    }
}

#[cfg(test)]
#[path = "deliveries_tests.rs"]
mod deliveries_tests;
