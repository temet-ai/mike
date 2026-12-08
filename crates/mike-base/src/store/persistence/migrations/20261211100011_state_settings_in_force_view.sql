-- #629: every setting and feature toggle as each machine has it configured, where its value comes
-- from, and when, through what and by whom it last changed (the newest config.change_log row for
-- its subject). A machine's own config.machine_settings row wins over the shared config.settings
-- row, the precedence PersistHandle::fetch_settings uses. Keys with no row read their compiled
-- default and are not listed; whether a key applies live or at restart is compiled metadata, which
-- the reader adds.
CREATE OR REPLACE VIEW state.settings_in_force AS
SELECT m.machine_uuid,
       'setting'::text AS kind,
       r.key,
       r.value,
       r.source,
       c.changed_at,
       c.via AS changed_via,
       c.actor AS changed_by,
       c.build_sha
  FROM (SELECT machine_uuid FROM projects.machines
        UNION
        SELECT machine_uuid FROM config.machine_settings) m
 CROSS JOIN LATERAL (
       SELECT DISTINCT ON (s.key) s.key, s.value, s.source, s.subject_key
         FROM (SELECT ms.key, ms.value, 'machine'::text AS source,
                      ms.key || '@' || ms.machine_uuid::text AS subject_key, 0 AS rank
                 FROM config.machine_settings ms
                WHERE ms.machine_uuid = m.machine_uuid
               UNION ALL
               SELECT cs.key, cs.value, 'shared'::text, cs.key, 1
                 FROM config.settings cs) s
        ORDER BY s.key, s.rank
       ) r
  LEFT JOIN LATERAL (
       SELECT l.changed_at, l.via, l.actor, l.build_sha
         FROM config.change_log l
        WHERE l.subject_kind = 'setting' AND l.subject_key = r.subject_key
        ORDER BY l.id DESC
        LIMIT 1
       ) c ON true
UNION ALL
SELECT m.machine_uuid,
       'toggle'::text,
       t.key,
       to_jsonb(t.enabled),
       'shared'::text,
       c.changed_at,
       c.via,
       c.actor,
       c.build_sha
  FROM (SELECT machine_uuid FROM projects.machines
        UNION
        SELECT machine_uuid FROM config.machine_settings) m
 CROSS JOIN config.feature_toggles t
  LEFT JOIN LATERAL (
       SELECT l.changed_at, l.via, l.actor, l.build_sha
         FROM config.change_log l
        WHERE l.subject_kind = 'toggle' AND l.subject_key = t.key
        ORDER BY l.id DESC
        LIMIT 1
       ) c ON true;
