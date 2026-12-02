use chrono::{DateTime, Utc};
use dashmap::DashMap;

use super::peers::{DeliveredRoster, RosterDelivery, next_roster_delivery};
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
        roster: &[RosterEntryDto],
        now: DateTime<Utc>,
    ) -> RosterDelivery {
        let previous = self.records.get(session_id).map(|r| r.value().clone());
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
        client_roster_in_body: bool,
        roster: &[RosterEntryDto],
        now: DateTime<Utc>,
    ) -> RosterDelivery {
        let previous = match self.records.get_mut(session_id) {
            Some(mut record) if client_roster_in_body || !record.awaiting_client => {
                record.awaiting_client = false;
                Some(record.roster.clone())
            }
            _ => None,
        };
        next_roster_delivery(previous.as_ref(), roster, now)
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
