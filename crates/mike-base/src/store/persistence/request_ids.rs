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

    pub async fn next_request_number(&self, session_db_id: i64) -> Result<i64, PersistError> {
        let mut conn = self.pool.acquire().await?;
        next_request_number(&mut conn, session_db_id).await
    }
}

pub async fn next_request_number(
    conn: &mut sqlx::PgConnection,
    session_db_id: i64,
) -> Result<i64, PersistError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COALESCE(max(request_number), 0) + 1 AS "next!"
             FROM requests.requests
            WHERE session_id = $1 AND request_number IS NOT NULL"#,
        session_db_id,
    )
    .fetch_one(&mut *conn)
    .await?)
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
