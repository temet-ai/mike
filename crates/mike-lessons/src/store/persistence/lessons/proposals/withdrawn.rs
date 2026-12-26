use sqlx::PgConnection;

use crate::store::persistence::PersistError;
use crate::store::persistence::lessons::changes::Cause;

pub const REFUTED: &str = "the operator refuted the correction behind it";
pub const NO_LONGER_REFUTED: &str = "the refutation behind its withdrawal no longer stands";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Followed {
    pub withdrawn: u64,
    pub restored: u64,
    pub overruled: u64,
}

pub async fn follow_refutations(conn: &mut PgConnection) -> Result<Followed, PersistError> {
    let overruled = sqlx::query(include_str!("sql/note_restored_by_hand.sql"))
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Cause::of(NO_LONGER_REFUTED, None).say(conn).await?;
    let restored = sqlx::query(include_str!("sql/restore_withdrawn.sql"))
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Cause::of(REFUTED, None).say(conn).await?;
    let withdrawn = sqlx::query(include_str!("sql/withdraw_refuted.sql"))
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Ok(Followed {
        withdrawn,
        restored,
        overruled,
    })
}
