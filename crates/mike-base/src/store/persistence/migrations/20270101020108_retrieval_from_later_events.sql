-- #718: labels for threads, projects and repeated asks from what happened later, without the operator.
--
-- A read or a checkpoint of a thread counts only when its result came back without an error.
--
-- None of these sources puts a model in force by itself (whole_point is false). Each labels only the cases in
-- which something happened, and which cases those are is not left to chance.
--
-- projects.locations holds the git remote a folder has now, and nothing said since when. A remote that was
-- read or renamed later looked as old as the folder. projects.location_origins keeps every remote a folder
-- had, with the time mike first knew it. For the folders that exist now that is the time of this migration.
--
-- A remote may carry a user name, a password or a token, and a history would keep it after it was replaced.
-- So only host and path are kept. A remote that does not come down to a plain host and path is not kept.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION projects.remote_key(of_url text)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE WHEN k.key ~ '^[a-z0-9.-]+(:[0-9]{1,5})?(/[a-z0-9._~+-]+)+$'
                 AND k.key !~ '(^|/)(gh[pousr]_|github_pat_|glpat-)' THEN k.key END
      FROM (SELECT lower(btrim(of_url)) AS url) u
     CROSS JOIN LATERAL (
           SELECT u.url ~ '^[a-z][a-z0-9+.-]*://' AS has_scheme,
                  regexp_replace(regexp_replace(u.url, '^[a-z][a-z0-9+.-]*://', ''), '^[^/]*@', '') AS rest) r
     CROSS JOIN LATERAL (
           SELECT regexp_replace(regexp_replace(regexp_replace(
                      CASE WHEN r.has_scheme THEN r.rest ELSE regexp_replace(r.rest, ':', '/') END,
                      '[?#].*$', ''), '/+$', ''), '\.git$', '') AS key) k
$$;

COMMENT ON FUNCTION projects.remote_key(text) IS
    'A git remote as host and path in small letters, the same for every way to write it. User names, passwords, tokens and queries are left out. NULL: it does not come down to a plain host and path.';

CREATE TABLE IF NOT EXISTS projects.location_origins (
    location_uuid  uuid        NOT NULL REFERENCES projects.locations (location_uuid) ON DELETE CASCADE,
    remote         text        NOT NULL,
    first_known_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (location_uuid, remote),
    CONSTRAINT location_origins_remote_is_host_and_path
        CHECK (remote ~ '^[a-z0-9.-]+(:[0-9]{1,5})?(/[a-z0-9._~+-]+)+$')
);

COMMENT ON TABLE projects.location_origins IS
    'Every git remote a location had, written by the trigger trg_locations_origin. Two folders that ever had the same remote are one repository, also after one of them was renamed.';
COMMENT ON COLUMN projects.location_origins.remote IS
    'Host and path from projects.remote_key, never the address itself, because an address can hold a password or token.';
COMMENT ON COLUMN projects.location_origins.first_known_at IS
    'When mike first knew this remote of this folder. For a remote from before the table it is the time of the migration, because nothing recorded the real one.';

CREATE OR REPLACE FUNCTION projects.record_location_origin() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO projects.location_origins (location_uuid, remote)
    SELECT NEW.location_uuid, k.remote
      FROM (SELECT projects.remote_key(NEW.origin_url) AS remote) k
     WHERE k.remote IS NOT NULL
    ON CONFLICT (location_uuid, remote) DO NOTHING;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS trg_locations_origin ON projects.locations;
CREATE TRIGGER trg_locations_origin
    AFTER INSERT OR UPDATE OF origin_url ON projects.locations
    FOR EACH ROW EXECUTE FUNCTION projects.record_location_origin();

INSERT INTO projects.location_origins (location_uuid, remote)
SELECT l.location_uuid, k.remote
  FROM projects.locations l
 CROSS JOIN LATERAL (SELECT projects.remote_key(l.origin_url) AS remote) k
 WHERE k.remote IS NOT NULL
ON CONFLICT (location_uuid, remote) DO NOTHING;

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('thread_status', '*', 'status_set_later', 1, 'session', 'fit',
     'Within a day a thread got the status done or parked, and its last state was not replaced. For done that state listed no work, blocker or question.',
     'Such a state was asked about while the thread was open. Most states are never closed this way, so it trains and puts no model in force.',
     false),
    ('thread_pick', '*', 'thread_checkpointed', 1, 'session', 'fit',
     'After the question the session replaced the state of one thread in that turn and of no other, and the thread''s own history shows it. The thread had been offered, and mike had not sent its card to that session.',
     'It says where the work of the turn was put. The message itself may have asked for something else, so it trains and puts no model in force. Turns without a checkpoint settle nothing.',
     false),
    ('thread_pick', '*', 'thread_checkpointed_not_offered', 1, 'session', 'fit',
     'After the question the session replaced the state of one thread in that turn and of no other, and the thread was not among the options.',
     'None of the options was the right one.',
     false),
    ('project_merge', 'same', 'remote_found_later', 1, 'git', 'fit',
     'A pair that mike was asked about while a git remote was missing, once the remotes of both folders are known. The inputs and mike''s answer are the ones of that time.',
     'One remote in both folders is one repository. They are two only when one checkout lies inside the other, each with its own remote and another repository name. Remotes that merely differ settle nothing, because a repository can be renamed.',
     false),
    ('project_merge', 'same', 'remote_hidden', 1, 'git', 'fit',
     'Two folders that look alike and whose git remotes settle the pair in the same way. The remote that was known last is hidden from the inputs.',
     'Nobody was asked about these pairs, and folders with a remote are easier than folders without one. They train and put no model in force.',
     false),
    ('repeats_group', '*', 'ask_replaced', 1, 'operator', 'fit',
     'A message that never got an answer, and the operator''s next one, which follows the same earlier request and so took its place.',
     'He sent the request again. It is found by its place in the conversation and not by how alike the words are. Now and then the second message may ask for something else.',
     false)
ON CONFLICT (point, axis, source) DO NOTHING;

UPDATE decisions.learning_sources
   SET whole_point = false,
       observes = 'The status a session wrote together with the last state of a thread, where it was not the one mike had suggested.',
       reason = 'The writer of the state says what it amounts to. mike never asks about a thread that is closed, so these states are easier than the ones it is asked about.'
 WHERE (point, axis, source) = ('thread_status', '*', 'status_with_state');

UPDATE decisions.learning_sources
   SET observes = 'A later checkpoint that replaced the state while the thread stayed open, also where mike had suggested another status.',
       reason = 'Work that went on was not finished. After more than a day it leaves open whether the thread was parked. A thread that was closed in between and opened again is left out.'
 WHERE (point, axis, source) = ('thread_status', '*', 'work_continued');

UPDATE decisions.learning_sources
   SET observes = 'The first thread call of the turn reads an offered thread whose card mike had not sent to that session, and the session checkpointed no single thread in that turn.'
 WHERE (point, axis, source) = ('thread_pick', '*', 'thread_opened');

UPDATE decisions.learning_sources
   SET observes = 'After the question the session replaced the state of one thread in that turn and of no other, and that thread was started after the question.'
 WHERE (point, axis, source) = ('thread_pick', '*', 'thread_started');

UPDATE decisions.learning_sources
   SET observes = 'The first thread call of the turn reads a thread that was not among the options, and the session checkpointed no single thread in that turn.'
 WHERE (point, axis, source) = ('thread_pick', '*', 'thread_opened_not_offered');
