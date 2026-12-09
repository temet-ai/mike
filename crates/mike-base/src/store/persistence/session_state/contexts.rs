use chrono::{DateTime, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::session_state::contexts::{
    ClientCause, ClientEvent, ContextCause, ContextRow, ProxySighting, ReportAt, Reporter,
    SightingSpan, assign,
};
use crate::store::persistence::{PersistError, PersistHandle};

const PRIMARY_ORIGINS: [i64; 2] = [1, 6];

struct StoredRow {
    id: i64,
    proxy_began_at: Option<DateTime<Utc>>,
    sighted_at: Option<DateTime<Utc>>,
    report_id: Option<i64>,
}

struct StoredReport {
    id: i64,
    cause: String,
    at: DateTime<Utc>,
}

struct Evidence {
    rows: Vec<StoredRow>,
    reports: Vec<ReportAt>,
}

impl PersistHandle {
    pub async fn record_proxy_compaction(
        &self,
        session_id: i64,
        sighting: ProxySighting,
    ) -> Result<Option<ContextRow>, PersistError> {
        let mut tx = self.pool.begin().await?;
        lock_session_contexts(&mut tx, session_id).await?;
        if !summary_known(&mut tx, session_id, &sighting.summary_sha256).await? {
            let began = previous_completion(&mut tx, session_id, sighting.root_request_id).await?;
            place_sighting(&mut tx, session_id, &sighting, began).await?;
            reconcile(&mut tx, session_id).await?;
        }
        let current = current_context_in(&mut tx, session_id).await?;
        tx.commit().await?;
        Ok(current)
    }

    pub async fn record_context_start(
        &self,
        session_id: i64,
        cause: ClientCause,
        reporter: Reporter,
        event: ClientEvent,
    ) -> Result<Option<ContextRow>, PersistError> {
        let mut tx = self.pool.begin().await?;
        lock_session_contexts(&mut tx, session_id).await?;
        let inserted = sqlx::query_scalar!(
            "INSERT INTO state.session_context_reports (session_id, event_id, cause, at, reporter)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (session_id, event_id) DO NOTHING
             RETURNING id",
            session_id,
            event.event_id,
            cause.as_str(),
            event.at,
            reporter.as_str(),
        )
        .fetch_optional(&mut *tx)
        .await?;
        if inserted.is_some() {
            reconcile(&mut tx, session_id).await?;
        }
        let current = current_context_in(&mut tx, session_id).await?;
        tx.commit().await?;
        Ok(current)
    }

    pub async fn current_context(
        &self,
        session_id: i64,
    ) -> Result<Option<ContextRow>, PersistError> {
        let mut conn = self.pool.acquire().await?;
        current_context_in(&mut conn, session_id).await
    }

    pub async fn current_context_of(
        &self,
        session_uuid: Uuid,
    ) -> Result<Option<ContextRow>, PersistError> {
        match self.session_row_id(session_uuid).await? {
            Some(session_id) => self.current_context(session_id).await,
            None => Ok(None),
        }
    }

    pub async fn record_proxy_compaction_of(
        &self,
        session_uuid: Uuid,
        sighting: ProxySighting,
    ) -> Result<Option<ContextRow>, PersistError> {
        match self.session_row_id(session_uuid).await? {
            Some(session_id) => self.record_proxy_compaction(session_id, sighting).await,
            None => Ok(None),
        }
    }
}

async fn lock_session_contexts(
    conn: &mut PgConnection,
    session_id: i64,
) -> Result<(), PersistError> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('state.session_contexts', $1)) AS locked",
        session_id,
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

async fn summary_known(
    conn: &mut PgConnection,
    session_id: i64,
    summary: &[u8; 32],
) -> Result<bool, PersistError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM state.session_contexts
                           WHERE session_id = $1 AND summary_sha256 = $2) AS "known!""#,
        session_id,
        summary.as_slice(),
    )
    .fetch_one(conn)
    .await?)
}

async fn previous_completion(
    conn: &mut PgConnection,
    session_id: i64,
    root_request_id: i64,
) -> Result<DateTime<Utc>, PersistError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce(
                    (SELECT r.completed_at FROM requests.requests r
                      WHERE r.session_id = $1 AND r.id < $2 AND r.completed_at IS NOT NULL
                        AND r.turn_origin_id = ANY($3) AND r.claude_code_agent_id IS NULL
                      ORDER BY r.completed_at DESC LIMIT 1),
                    s.first_seen) AS "began!"
             FROM sessions.sessions s WHERE s.id = $1"#,
        session_id,
        root_request_id,
        &PRIMARY_ORIGINS[..],
    )
    .fetch_one(conn)
    .await?)
}

async fn place_sighting(
    conn: &mut PgConnection,
    session_id: i64,
    sighting: &ProxySighting,
    began: DateTime<Utc>,
) -> Result<(), PersistError> {
    let evidence = load_evidence(conn, session_id).await?;
    let provisional = SightingSpan {
        row_id: i64::MIN,
        began,
        sighted: sighting.sighted_at,
    };
    let mut spans = spans_of(&evidence.rows);
    spans.push(provisional);
    let own_row = assign(&spans, &evidence.reports)
        .into_iter()
        .find(|(_, row)| *row == Some(i64::MIN))
        .and_then(|(report, _)| {
            evidence
                .rows
                .iter()
                .find(|r| r.report_id == Some(report) && r.sighted_at.is_none())
                .map(|r| r.id)
        });
    sqlx::query!(
        "WITH filled AS (
             UPDATE state.session_contexts
                SET summary_sha256 = $2, root_request_id = $3, proxy_began_at = $4, sighted_at = $5
              WHERE id = $6
             RETURNING id)
         INSERT INTO state.session_contexts
                (session_id, began_at, cause, summary_sha256, root_request_id, proxy_began_at,
                 sighted_at, reported_by)
         SELECT $1, $4, 'compacted', $2, $3, $4, $5, 'proxy'
          WHERE NOT EXISTS (SELECT 1 FROM filled)",
        session_id,
        sighting.summary_sha256.as_slice(),
        sighting.root_request_id,
        began,
        sighting.sighted_at,
        own_row,
    )
    .execute(conn)
    .await?;
    Ok(())
}

fn spans_of(rows: &[StoredRow]) -> Vec<SightingSpan> {
    rows.iter()
        .filter_map(|row| {
            Some(SightingSpan {
                row_id: row.id,
                began: row.proxy_began_at?,
                sighted: row.sighted_at?,
            })
        })
        .collect()
}

async fn load_evidence(conn: &mut PgConnection, session_id: i64) -> Result<Evidence, PersistError> {
    let rows = sqlx::query_as!(
        StoredRow,
        "SELECT id, proxy_began_at, sighted_at, report_id FROM state.session_contexts
          WHERE session_id = $1 AND began_at > now() - interval '30 days'",
        session_id,
    )
    .fetch_all(&mut *conn)
    .await?;
    let reports = sqlx::query_as!(
        StoredReport,
        "SELECT id, cause, at FROM state.session_context_reports
          WHERE session_id = $1 AND at > now() - interval '30 days'",
        session_id,
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| ReportAt {
        report_id: r.id,
        cause: if r.cause == ContextCause::Cleared.as_str() {
            ClientCause::Cleared
        } else {
            ClientCause::Compacted
        },
        at: r.at,
    })
    .collect();
    Ok(Evidence { rows, reports })
}

async fn reconcile(conn: &mut PgConnection, session_id: i64) -> Result<(), PersistError> {
    let evidence = load_evidence(conn, session_id).await?;
    let spans = spans_of(&evidence.rows);
    let assignment = assign(&spans, &evidence.reports);
    let row_ids: Vec<i64> = spans.iter().map(|s| s.row_id).collect();
    let row_reports: Vec<Option<i64>> = row_ids
        .iter()
        .map(|row| {
            assignment
                .iter()
                .find(|(_, matched)| *matched == Some(*row))
                .map(|(report, _)| *report)
        })
        .collect();
    let unmatched: Vec<i64> = assignment
        .iter()
        .filter(|(_, matched)| matched.is_none())
        .map(|(report, _)| *report)
        .collect();
    apply_assignment(conn, session_id, &row_ids, &row_reports, &unmatched).await
}

async fn apply_assignment(
    conn: &mut PgConnection,
    session_id: i64,
    row_ids: &[i64],
    row_reports: &[Option<i64>],
    unmatched: &[i64],
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE state.session_contexts c
            SET report_id = NULL, client_reported_at = NULL
           FROM unnest($1::bigint[], $2::bigint[]) AS d(row_id, report_id)
          WHERE c.id = d.row_id AND c.report_id IS DISTINCT FROM d.report_id",
        row_ids,
        row_reports as &[Option<i64>],
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE state.session_contexts c
            SET report_id = d.report_id,
                client_reported_at = r.at,
                began_at = CASE WHEN d.report_id IS NULL THEN c.proxy_began_at
                                ELSE least(r.at, c.sighted_at) END
           FROM unnest($1::bigint[], $2::bigint[]) AS d(row_id, report_id)
           LEFT JOIN state.session_context_reports r ON r.id = d.report_id
          WHERE c.id = d.row_id",
        row_ids,
        row_reports as &[Option<i64>],
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO state.session_contexts
                (session_id, began_at, cause, report_id, client_reported_at, reported_by)
         SELECT $1, r.at, r.cause, r.id, r.at, r.reporter
           FROM state.session_context_reports r
          WHERE r.id = ANY($2)
            AND NOT EXISTS (SELECT 1 FROM state.session_contexts c WHERE c.report_id = r.id)",
        session_id,
        unmatched,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn current_context_in(
    conn: &mut PgConnection,
    session_id: i64,
) -> Result<Option<ContextRow>, PersistError> {
    let row = sqlx::query!(
        r#"SELECT id AS "id!", began_at AS "began_at!", cause AS "cause!", summary_sha256
             FROM state.current_context($1)"#,
        session_id,
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.and_then(|row| {
        Some(ContextRow {
            id: row.id,
            began_at: row.began_at,
            cause: ContextCause::parse(&row.cause)?,
            summary_sha256: row.summary_sha256,
        })
    }))
}
