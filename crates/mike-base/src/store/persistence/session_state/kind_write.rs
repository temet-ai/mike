use crate::session_state::kind::{KindRule, SessionKind};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredKind {
    pub kind: SessionKind,
    pub rule: KindRule,
}

impl StoredKind {
    pub fn of(kind: Option<&str>, rule: Option<&str>) -> Option<Self> {
        Some(StoredKind {
            kind: SessionKind::parse(kind?)?,
            rule: KindRule::parse(rule?)?,
        })
    }

    pub fn after(stored: Option<StoredKind>, found: StoredKind) -> StoredKind {
        match stored {
            Some(old) if !found.rule.supersedes(Some(old.rule)) => old,
            _ => found,
        }
    }
}

impl PersistHandle {
    pub async fn record_kind<'e, E>(
        executor: E,
        session_id: i64,
        kind: SessionKind,
        rule: KindRule,
    ) -> Result<bool, PersistError>
    where
        E: sqlx::PgExecutor<'e>,
    {
        let written = Self::record_kinds(executor, &[(session_id, kind, rule)]).await?;
        Ok(written > 0)
    }

    pub async fn record_kinds<'e, E>(
        executor: E,
        kinds: &[(i64, SessionKind, KindRule)],
    ) -> Result<u64, PersistError>
    where
        E: sqlx::PgExecutor<'e>,
    {
        if kinds.is_empty() {
            return Ok(0);
        }
        let ids: Vec<i64> = kinds.iter().map(|(id, _, _)| *id).collect();
        let names: Vec<String> = kinds
            .iter()
            .map(|(_, kind, _)| kind.as_str().to_owned())
            .collect();
        let rules: Vec<String> = kinds
            .iter()
            .map(|(_, _, rule)| rule.as_str().to_owned())
            .collect();
        let written = sqlx::query!(
            "UPDATE sessions.sessions s
                SET kind = u.kind, kind_rule = u.rule
               FROM (SELECT DISTINCT ON (id) id, kind, rule
                       FROM unnest($1::bigint[], $2::text[], $3::text[]) AS w(id, kind, rule)
                      ORDER BY id, sessions.kind_rule_rank(rule) DESC) u
              WHERE s.id = u.id
                AND sessions.kind_rule_supersedes(u.rule, s.kind_rule)",
            &ids,
            &names,
            &rules,
        )
        .execute(executor)
        .await?;
        Ok(written.rows_affected())
    }

    pub async fn stored_kind(&self, session_id: i64) -> Result<Option<StoredKind>, PersistError> {
        let row = sqlx::query!(
            "SELECT kind, kind_rule FROM sessions.sessions WHERE id = $1",
            session_id,
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(|row| StoredKind::of(row.kind.as_deref(), row.kind_rule.as_deref())))
    }
}
