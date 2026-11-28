use dashmap::DashMap;
use uuid::Uuid;

use crate::store::persistence::dossier_repo::{DossierDb, DossierPersist as _};
use crate::store::persistence::prompt_classification::MissedClassifications;
use crate::store::persistence::{PersistError, PersistHandle};

const CAPACITY: usize = 8192;

#[derive(Default)]
pub(super) struct ClassifiedSessionsMemo {
    classified: DashMap<i64, String>,
    uuids: DashMap<i64, Uuid>,
}

pub(super) struct Unchecked<'a> {
    pub(super) session_ids: Vec<i64>,
    memo: &'a ClassifiedSessionsMemo,
}

impl ClassifiedSessionsMemo {
    pub(super) async fn unchecked<'a>(
        &'a self,
        persist: &PersistHandle,
        session_ids: &[i64],
        classifier_version: &str,
    ) -> Result<Unchecked<'a>, PersistError> {
        self.forget_missed(persist, session_ids).await?;
        let session_ids = session_ids
            .iter()
            .copied()
            .filter(|id| {
                self.classified
                    .get(id)
                    .is_none_or(|version| version.as_str() != classifier_version)
            })
            .collect();
        Ok(Unchecked {
            session_ids,
            memo: self,
        })
    }

    async fn forget_missed(
        &self,
        persist: &PersistHandle,
        session_ids: &[i64],
    ) -> Result<(), PersistError> {
        let missed = persist.memo::<MissedClassifications>();
        if missed.is_empty() {
            return Ok(());
        }
        let remembered: Vec<i64> = session_ids
            .iter()
            .copied()
            .filter(|id| self.classified.contains_key(id))
            .collect();
        for id in remembered {
            match self.uuid_for(persist.dossier(), id).await? {
                Some(uuid) if !missed.take(uuid) => {}
                _ => {
                    self.classified.remove(&id);
                }
            }
        }
        Ok(())
    }

    async fn uuid_for(&self, db: DossierDb<'_>, id: i64) -> Result<Option<Uuid>, PersistError> {
        if let Some(uuid) = self.uuids.get(&id) {
            return Ok(Some(*uuid));
        }
        if self.uuids.len() >= CAPACITY {
            self.uuids.clear();
        }
        let found = db.session_uuids(&[id]).await?;
        for (id, uuid) in &found {
            self.uuids.insert(*id, *uuid);
        }
        Ok(found.into_iter().map(|(_, uuid)| uuid).next())
    }
}

impl Unchecked<'_> {
    pub(super) fn remember_classified(&self, pending_sessions: &[i64], classifier_version: &str) {
        let classified = &self.memo.classified;
        for id in &self.session_ids {
            if pending_sessions.contains(id) {
                continue;
            }
            if classified.len() >= CAPACITY && !classified.contains_key(id) {
                classified.clear();
            }
            classified.insert(*id, classifier_version.to_owned());
        }
    }
}

impl DossierDb<'_> {
    async fn session_uuids(self, ids: &[i64]) -> Result<Vec<(i64, Uuid)>, PersistError> {
        crate::metrics::time_db("dossier_session_uuids", async move {
            let rows = sqlx::query!(
                "SELECT id, session_uuid FROM sessions.sessions WHERE id = ANY($1)",
                ids,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(|r| (r.id, r.session_uuid)).collect())
        })
        .await
    }
}

#[cfg(test)]
#[path = "classify_memo_tests.rs"]
mod classify_memo_tests;
