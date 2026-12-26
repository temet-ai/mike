use uuid::Uuid;

#[cfg(test)]
use super::{Placement, SuppliedLesson};
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons_repo::LessonsDb;

const PUT_IN_BY_THE_PROXY: &str = "proxy";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Inserted {
    pub rows: u64,
    pub from_client: i32,
    pub client_bytes: i64,
}

impl Inserted {
    pub(super) fn of(rows: &[(String, i32)]) -> Self {
        let from_client = || {
            rows.iter()
                .filter(|(route, _)| route != PUT_IN_BY_THE_PROXY)
        };
        Self {
            rows: rows.len() as u64,
            from_client: i32::try_from(from_client().count()).unwrap_or(i32::MAX),
            client_bytes: from_client().map(|(_, bytes)| i64::from(*bytes)).sum(),
        }
    }
}

impl LessonsDb<'_> {
    #[cfg(test)]
    pub(crate) async fn record_supplied_lessons(
        self,
        request_id: i64,
        session: Uuid,
        lessons: &[SuppliedLesson],
        placement: Placement,
    ) -> Result<u64, PersistError> {
        let inserted = self
            .insert_supplied_lessons(request_id, session, lessons, placement)
            .await?;
        Ok(inserted.rows)
    }

    pub async fn confirm_lesson_delivery(
        self,
        session: Uuid,
        inserted: Inserted,
    ) -> Result<(), PersistError> {
        if inserted.from_client == 0 {
            return Ok(());
        }
        crate::metrics::time_db("confirm_lesson_delivery", async move {
            sqlx::query(include_str!("confirm_delivery.sql"))
                .bind(session)
                .bind(inserted.from_client)
                .bind(inserted.client_bytes)
                .execute(self.pool())
                .await?;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
#[path = "confirmed_tests.rs"]
mod tests;
