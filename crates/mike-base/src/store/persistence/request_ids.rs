use std::collections::VecDeque;

use tokio::sync::Mutex;

use super::{PersistError, PersistHandle};

const BLOCK: i64 = 64;

#[derive(Default)]
pub struct RequestIdBlock {
    ids: Mutex<VecDeque<i64>>,
}

impl PersistHandle {
    pub async fn reserve_request_id(&self) -> Result<i64, PersistError> {
        let block = self.memo::<RequestIdBlock>();
        let mut ids = block.ids.lock().await;
        if let Some(id) = ids.pop_front() {
            return Ok(id);
        }
        let mut fresh: Vec<i64> = sqlx::query_scalar!(
            r#"SELECT nextval('requests.requests_id_seq') AS "id!"
                 FROM generate_series(1, $1::bigint)"#,
            BLOCK,
        )
        .fetch_all(&self.pool)
        .await?;
        fresh.sort_unstable();
        ids.extend(fresh);
        ids.pop_front()
            .ok_or(PersistError::Database(sqlx::Error::RowNotFound))
    }
}

pub async fn reserve_turn_id(tx: &mut sqlx::PgConnection) -> Result<i64, PersistError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT nextval('memory.operator_turns_id_seq') AS "id!""#)
            .fetch_one(&mut *tx)
            .await?,
    )
}

pub async fn reserve_instance_id(tx: &mut sqlx::PgConnection) -> Result<i64, PersistError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT nextval('agents.instances_id_seq') AS "id!""#)
            .fetch_one(&mut *tx)
            .await?,
    )
}
