use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::super::WorkThreadError;

#[derive(Debug, Clone)]
pub struct OpenCardRow {
    pub thread_id: i64,
    pub project_id: i64,
    pub slug: String,
    pub title: String,
    pub goal: String,
    pub status: String,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub last_session_uuid: Option<Uuid>,
    pub last_checkpoint_at: DateTime<Utc>,
    pub text: String,
    pub content_hash: String,
    pub stale_text: Option<String>,
    pub state_at: Option<DateTime<Utc>>,
    pub linked_sessions: Vec<Uuid>,
    pub checkout_dirs: Vec<String>,
    pub latest_ord: Option<i64>,
    pub writer_sessions: Vec<Uuid>,
    pub writer_ords: Vec<i64>,
    pub unattributed_ord: Option<i64>,
}

struct ThreadCards;

const CLOSED_THREAD_SLUGS: &str = "SELECT project_id, slug
  FROM work.threads
 WHERE status NOT IN ('active', 'implementing', 'review', 'in-progress')
 ORDER BY project_id, slug";

impl crate::store::persistence::launch_repo::LaunchDb<'_> {
    pub async fn thread_cards_generation(self) -> Result<i64, WorkThreadError> {
        self.kept_generation::<ThreadCards, _, _, _>(|| self.read_thread_cards_generation())
            .await
    }

    async fn read_thread_cards_generation(self) -> Result<i64, WorkThreadError> {
        let generation = crate::metrics::time_db("thread_cards_generation", async move {
            sqlx::query_scalar!(
                r#"SELECT generation AS "generation!"
                     FROM memory.change_generations
                    WHERE name = 'thread_cards'"#
            )
            .fetch_one(self.pool())
            .await
        })
        .await?;
        Ok(generation)
    }

    pub async fn closed_thread_slugs(self) -> Result<Vec<(i64, String)>, WorkThreadError> {
        Ok(crate::metrics::time_db("closed_thread_slugs", async move {
            sqlx::query_as::<_, (i64, String)>(CLOSED_THREAD_SLUGS)
                .fetch_all(self.pool())
                .await
        })
        .await?)
    }

    pub async fn open_thread_cards(self) -> Result<Vec<OpenCardRow>, WorkThreadError> {
        let rows = crate::metrics::time_db("open_thread_cards", async move {
            sqlx::query_as!(
                OpenCardRow,
                r#"WITH open_threads AS (
                       SELECT t.id, t.project_id, t.slug, COALESCE(t.title, t.slug) AS title,
                              COALESCE(t.goal, '') AS goal, t.status, t.branch, t.worktree,
                              t.last_session_uuid,
                              GREATEST(t.updated_at, s.updated_at) AS checkpoint_at,
                              s.updated_at AS state_at
                         FROM work.threads t
                         LEFT JOIN work.thread_state s ON s.thread_id = t.id
                        WHERE t.status IN ('active', 'implementing', 'review', 'in-progress')
                   ), linked AS (
                       SELECT x.thread_id,
                              array_agg(DISTINCT x.session_uuid) AS sessions,
                              array_agg(DISTINCT ss.cwd) FILTER (
                                  WHERE ss.cwd ~ 'worktrees/[^/]'
                                     OR l.parent_location_uuid IS NOT NULL
                                        AND (ss.cwd = l.root_path
                                             OR starts_with(ss.cwd, l.root_path || '/'))) AS worktree_dirs
                         FROM work.thread_sessions x
                         JOIN open_threads o ON o.id = x.thread_id
                         LEFT JOIN sessions.sessions ss ON ss.session_uuid = x.session_uuid
                         LEFT JOIN projects.locations l ON l.location_uuid = ss.location_uuid
                        GROUP BY x.thread_id
                   ), writers AS (
                       SELECT l.thread_id, l.session_uuid, max(l.ord)::bigint AS ord
                         FROM work.thread_log l
                         JOIN open_threads o ON o.id = l.thread_id
                        GROUP BY l.thread_id, l.session_uuid
                   ), log AS (
                       SELECT w.thread_id,
                              max(w.ord) AS latest_ord,
                              array_agg(w.session_uuid ORDER BY w.session_uuid)
                                  FILTER (WHERE w.session_uuid IS NOT NULL) AS sessions,
                              array_agg(w.ord ORDER BY w.session_uuid)
                                  FILTER (WHERE w.session_uuid IS NOT NULL) AS ords,
                              max(w.ord) FILTER (WHERE w.session_uuid IS NULL) AS unattributed_ord
                         FROM writers w
                        GROUP BY w.thread_id
                   )
                   SELECT o.id AS "thread_id!",
                          o.project_id AS "project_id!",
                          o.slug AS "slug!",
                          o.title AS "title!",
                          o.goal AS "goal!",
                          o.status AS "status!",
                          o.branch,
                          o.worktree,
                          o.last_session_uuid,
                          o.checkpoint_at AS "last_checkpoint_at!",
                          c.text AS "text!",
                          c.content_hash AS "content_hash!",
                          c.stale_text AS "stale_text?",
                          o.state_at AS "state_at?",
                          COALESCE(l.sessions, '{}') AS "linked_sessions!",
                          COALESCE(l.worktree_dirs, '{}') AS "checkout_dirs!",
                          g.latest_ord AS "latest_ord?",
                          COALESCE(g.sessions, '{}') AS "writer_sessions!",
                          COALESCE(g.ords, '{}') AS "writer_ords!",
                          g.unattributed_ord AS "unattributed_ord?"
                     FROM open_threads o
                     JOIN work.thread_cards c ON c.thread_id = o.id
                     LEFT JOIN linked l ON l.thread_id = o.id
                     LEFT JOIN log g ON g.thread_id = o.id
                    ORDER BY o.project_id, o.slug"#
            )
            .fetch_all(self.pool())
            .await
        })
        .await?;
        Ok(rows)
    }
}
