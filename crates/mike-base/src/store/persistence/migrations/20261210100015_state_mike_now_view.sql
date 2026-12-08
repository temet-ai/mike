-- #629: one row per machine with a boot: its newest boot, whether it is up, the newest migration
-- its binary embeds against the ledger's, the settings generation it has loaded against the
-- current one, its listener and change feed, the worker roles it holds counted by status, its
-- LLM links and dependencies, its limiter windows, and today's LLM spend (llm.daily_spend has no
-- machine, so spend is the database's whole day, the same on every row) with the configured
-- ceiling (NULL when the compiled default applies). Each dependency carries its own condition, and
-- an openrouter_credit row also carries effective, the cross-machine rule of
-- state.openrouter_credit (NULL for other dependencies). ledger_ahead and settings_behind are NULL
-- for a boot from a build that does not record the fact.
-- The ledger and today's spend are read through functions with string bodies, so the view records
-- no dependency on public._sqlx_migrations or llm.daily_spend: tools and tests that drop and rebuild
-- those tables keep working.
CREATE OR REPLACE FUNCTION state.ledger_max() RETURNS bigint
    LANGUAGE sql STABLE
    AS $fn$ SELECT max(version) FROM public._sqlx_migrations WHERE success $fn$;

CREATE OR REPLACE FUNCTION state.spend_today(OUT spend_today jsonb, OUT spend_today_usd float8)
    LANGUAGE sql STABLE
    AS $fn$
    SELECT COALESCE(jsonb_object_agg(s.role, s.cost_usd), '{}'::jsonb),
           COALESCE(sum(s.cost_usd), 0)::float8
      FROM (SELECT ds.role, sum(ds.cost_usd) AS cost_usd
              FROM llm.daily_spend ds
             WHERE ds.day = (now() AT TIME ZONE 'utc')::date
             GROUP BY ds.role) s
    $fn$;

CREATE OR REPLACE VIEW state.mike_now AS
SELECT n.machine_uuid,
       n.name,
       n.up,
       n.up_basis,
       b.id AS boot_id,
       b.boot_generation,
       b.build_version,
       b.build_sha,
       b.started_at,
       b.stopped_at,
       b.heartbeat_at,
       b.db_tier,
       b.migration_version AS binary_migration_max,
       ledger.ledger_max,
       ledger.ledger_max > b.migration_version AS ledger_ahead,
       b.settings_version,
       b.settings_loaded_at,
       g.generation AS generation_now,
       b.settings_version < g.generation AS settings_behind,
       b.restart_pending,
       b.listener,
       b.listener_since,
       b.last_notice_at,
       b.feed,
       b.feed_since,
       b.known_roles,
       b.expected_workers,
       COALESCE(roles.counts, '{}'::jsonb) AS role_counts,
       COALESCE(links.links, '[]'::jsonb) AS links,
       COALESCE(deps.dependencies, '[]'::jsonb) AS dependencies,
       COALESCE(windows.limiter_windows, '[]'::jsonb) AS limiter_windows,
       spend.spend_today,
       spend.spend_today_usd,
       ceiling.value AS spend_ceiling_usd
  FROM state.machine_now n
  JOIN state.boots b ON b.id = n.boot_id
 CROSS JOIN (SELECT state.ledger_max() AS ledger_max) ledger
  LEFT JOIN memory.change_generations g ON g.name = 'settings_in_force'
  LEFT JOIN (
       SELECT r.holder_machine, jsonb_object_agg(r.status, r.roles) AS counts
         FROM (SELECT holder_machine, status, count(*) AS roles
                 FROM state.worker_roles
                WHERE holder_machine IS NOT NULL
                GROUP BY holder_machine, status) r
        GROUP BY r.holder_machine
       ) roles ON roles.holder_machine = n.machine_uuid
  LEFT JOIN (
       SELECT ml.machine_uuid,
              jsonb_agg(jsonb_build_object(
                  'link', ml.link, 'condition', ml.condition,
                  'detail', ml.capability_detail,
                  'failed_capability', ml.failed_capability,
                  'failing_since', ml.failing_since, 'open_until', ml.open_until,
                  'hold_until', ml.hold_until, 'timeout_streak', ml.timeout_streak,
                  'updated_at', ml.updated_at) ORDER BY ml.link) AS links
         FROM state.machine_links ml
        GROUP BY ml.machine_uuid
       ) links ON links.machine_uuid = n.machine_uuid
  LEFT JOIN (
       SELECT d.machine_uuid,
              jsonb_agg(jsonb_build_object(
                  'dependency', d.dependency, 'scope', d.scope, 'condition', d.condition,
                  'since', d.since, 'checked_at', d.checked_at,
                  'affects_sessions', d.affects_sessions, 'detail', d.detail,
                  'effective', c.condition)
                  ORDER BY d.dependency, d.scope) AS dependencies
         FROM state.dependencies d
         LEFT JOIN state.openrouter_credit c
                ON d.dependency = 'openrouter_credit' AND c.scope = d.scope
        GROUP BY d.machine_uuid
       ) deps ON deps.machine_uuid = n.machine_uuid
  LEFT JOIN (
       SELECT w.machine_uuid,
              jsonb_agg(jsonb_build_object(
                  'limiter', w.limiter, 'window', w."window", 'role', w.role,
                  'used', w.used, 'window_start', w.window_start, 'updated_at', w.updated_at)
                  ORDER BY w.limiter, w."window", w.role) AS limiter_windows
         FROM state.llm_limiter_windows w
        GROUP BY w.machine_uuid
       ) windows ON windows.machine_uuid = n.machine_uuid
 CROSS JOIN state.spend_today() spend
  LEFT JOIN state.settings_in_force ceiling
         ON ceiling.machine_uuid = n.machine_uuid
        AND ceiling.kind = 'setting'
        AND ceiling.key = 'llm.daily_spend_ceiling_usd';
