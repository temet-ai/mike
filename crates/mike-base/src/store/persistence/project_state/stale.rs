use uuid::Uuid;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StalePlacement {
    pub id: i64,
    pub session_uuid: Uuid,
    pub cwd: Option<String>,
    pub location_uuid: Option<Uuid>,
    pub expected: Option<Uuid>,
}

impl PersistHandle {
    pub async fn stale_placements(
        &self,
        machine: Uuid,
    ) -> Result<Vec<StalePlacement>, PersistError> {
        Ok(sqlx::query_as!(
            StalePlacement,
            r#"WITH s AS (
                 SELECT s.id, s.session_uuid, s.cwd, s.location_uuid,
                        rtrim(s.cwd, '/') AS trimmed,
                        (stored.repository_origins IS NOT NULL
                         AND starts_with(s.cwd, rtrim(stored.root_path, '/') || '/')) AS in_folder,
                        COALESCE((rtrim(s.cwd, '/') || '/') ~ '^(/tmp/|/var/folders/|/private/tmp/|/private/var/folders/|__)'
                                 OR ((rtrim(s.cwd, '/') || '/') ~ '(/\.cache/|/\.local/state/|/warm/cwd|\{parent\})'
                                     AND (rtrim(s.cwd, '/') || '/') !~ '/\.local/state/temet-work/worktrees/'), false) AS transient,
                        substring(s.cwd from
                          '/claude-[0-9]+/[^/]+/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/scratchpad(/|$)')::uuid
                          AS parent_uuid,
                        substring(s.cwd from '^(/home/[^/]+|/Users/[^/]+|/root)(/|$)') AS home_root
                   FROM sessions.sessions s
                   JOIN projects.locations stored ON stored.location_uuid = s.location_uuid
                  WHERE s.machine_uuid = $1
                    AND projects.session_is_automatic(s.project_resolution, s.location_uuid)
                    AND NULLIF(rtrim(s.cwd, '/'), '') IS NOT NULL
                    AND stored.gone_at IS NULL
               ), expected AS (
                 SELECT s.*, COALESCE(
                          (SELECT ps.location_uuid FROM sessions.sessions ps
                             JOIN projects.locations pl ON pl.location_uuid = ps.location_uuid AND pl.gone_at IS NULL
                            WHERE ps.session_uuid = s.parent_uuid AND ps.session_uuid <> s.session_uuid),
                          projects.deepest_location($1, s.trimmed),
                          CASE WHEN s.in_folder THEN s.location_uuid END,
                          (SELECT l.location_uuid FROM projects.locations l
                             JOIN projects.projects lp ON lp.id = l.project_id
                            WHERE NOT s.transient AND s.home_root IS NOT NULL
                              AND l.machine_uuid = $1 AND l.gone_at IS NULL
                              AND starts_with(lp.project_path, 'machine:')
                              AND (rtrim(l.root_path, '/') = s.trimmed
                                   OR starts_with(s.trimmed, rtrim(l.root_path, '/') || '/'))
                              AND (split_part(substr(s.trimmed, length(s.home_root) + 2), '/', 1) = ''
                                   OR NOT projects.folder_holds_projects($1, s.home_root || '/'
                                    || split_part(substr(s.trimmed, length(s.home_root) + 2), '/', 1)))
                            ORDER BY length(rtrim(l.root_path, '/')) DESC, l.location_uuid
                            LIMIT 1)) AS expected
                   FROM s
               )
               SELECT id AS "id!", session_uuid AS "session_uuid!", cwd, location_uuid, expected
                 FROM expected
                WHERE location_uuid IS DISTINCT FROM expected
                ORDER BY id"#,
            machine,
        )
        .fetch_all(self.pool())
        .await?)
    }
}
