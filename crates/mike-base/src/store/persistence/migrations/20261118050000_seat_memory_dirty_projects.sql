-- memory.seat_memory_dirty: the projects whose seat sources changed since the seat_memory_index
-- worker last refreshed them, so a refresh rebuilds only those projects.
--
-- Until now the three source triggers bumped the 'seat_memory_sources' generation on every
-- insert into launch.launches, launch.fleet_events and mailbox.messages. Mail arrives all the
-- time, so the generation moved every 30 s tick and refresh.sql ran memory.seat_memory() for
-- every project with a launch (69 projects, 692 ms per run on the capture data).
--
-- The triggers now read their transition table, mark the projects those rows can change, and
-- bump the generation only when they marked a project that was not already marked. Which
-- project a row affects follows memory.seat_memory (20261109130000):
--   launch.launches    the project of the launched session (sessions.session_uuid);
--   launch.fleet_events  report_filed, verdict_recorded and task-carrying events: the projects of
--                      every session launched in the event's run, and of the event's session;
--   mailbox.messages   the project of the recipient and of the sender, each only when that
--                      session was launched as a fleet seat (a launch with a run_id). Mail
--                      between sessions that were never fleet seats marks nothing.
-- Sources that change without a trigger (turns closing, notes, thread entries, launch updates)
-- are still picked up by the worker's 30-minute full pass.
--
-- refresh.sql claims the set with DELETE ... RETURNING in the same statement that rebuilds it.

SET LOCAL lock_timeout = '10s';

CREATE TABLE IF NOT EXISTS memory.seat_memory_dirty (
    project_id bigint      PRIMARY KEY REFERENCES projects.projects(id) ON DELETE CASCADE,
    marked_at  timestamptz NOT NULL DEFAULT now()
);

COMMENT ON TABLE memory.seat_memory_dirty IS
    'Projects whose seat-memory sources changed since the seat_memory_index worker last rebuilt them; marked by triggers on launch.launches, launch.fleet_events and mailbox.messages, claimed by refresh.sql.';

CREATE OR REPLACE FUNCTION memory.mark_seat_memory_dirty(p_project_ids bigint[])
RETURNS void
LANGUAGE sql
AS $function$
    WITH marked AS (
        INSERT INTO memory.seat_memory_dirty (project_id)
        SELECT DISTINCT p.project_id
          FROM unnest(p_project_ids) AS p(project_id)
         WHERE p.project_id IS NOT NULL
         ORDER BY p.project_id
        ON CONFLICT (project_id) DO NOTHING
        RETURNING 1
    )
    UPDATE memory.change_generations
       SET generation = generation + 1, changed_at = now()
     WHERE name = 'seat_memory_sources'
       AND EXISTS (SELECT 1 FROM marked);
$function$;

CREATE OR REPLACE FUNCTION memory.seat_memory_dirty_from_launches()
RETURNS trigger
LANGUAGE plpgsql
AS $function$
BEGIN
    PERFORM memory.mark_seat_memory_dirty(ARRAY(
        SELECT s.project_id
          FROM new_rows n
          JOIN sessions.sessions s ON s.session_uuid = n.session_uuid));
    RETURN NULL;
END;
$function$;

CREATE OR REPLACE FUNCTION memory.seat_memory_dirty_from_fleet_events()
RETURNS trigger
LANGUAGE plpgsql
AS $function$
BEGIN
    PERFORM memory.mark_seat_memory_dirty(ARRAY(
        WITH hit AS (
            SELECT n.run_id, n.session_uuid
              FROM new_rows n
             WHERE n.kind IN ('report_filed', 'verdict_recorded') OR n.task IS NOT NULL
        ), touched AS (
            SELECT l.session_uuid
              FROM hit h
              JOIN launch.launches l ON l.run_id = h.run_id
            UNION
            SELECT h.session_uuid FROM hit h WHERE h.session_uuid IS NOT NULL
        )
        SELECT s.project_id
          FROM touched t
          JOIN sessions.sessions s ON s.session_uuid = t.session_uuid));
    RETURN NULL;
END;
$function$;

CREATE OR REPLACE FUNCTION memory.seat_memory_dirty_from_mail()
RETURNS trigger
LANGUAGE plpgsql
AS $function$
BEGIN
    PERFORM memory.mark_seat_memory_dirty(ARRAY(
        SELECT s.project_id
          FROM new_rows n
         CROSS JOIN LATERAL (VALUES (n.to_session_id), (n.from_session_id)) AS e(session_id)
          JOIN sessions.sessions s ON s.id = e.session_id
         WHERE EXISTS (SELECT 1 FROM launch.launches l
                        WHERE l.session_uuid = s.session_uuid AND l.run_id IS NOT NULL)));
    RETURN NULL;
END;
$function$;

CREATE OR REPLACE TRIGGER trg_launches_seat_memory_generation
    AFTER INSERT ON launch.launches
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.seat_memory_dirty_from_launches();
CREATE OR REPLACE TRIGGER trg_fleet_events_seat_memory_generation
    AFTER INSERT ON launch.fleet_events
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.seat_memory_dirty_from_fleet_events();
CREATE OR REPLACE TRIGGER trg_mailbox_messages_seat_memory_generation
    AFTER INSERT ON mailbox.messages
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.seat_memory_dirty_from_mail();
