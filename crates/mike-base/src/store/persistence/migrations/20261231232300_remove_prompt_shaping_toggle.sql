-- #1082: the client_serves_prompt_shaping toggle and its route GET /api/sessions/{id}/prompt-shaping
-- are gone: nothing called them.
--
-- The other toggles that let tether take a stage over are on by default from this build. Applying a
-- features preset stored every switch, these included, with the old default, off. Such a row would
-- keep tether from serving a session once it is installed, so a stored off goes and the default
-- counts. Without tether they change nothing.
SET LOCAL lock_timeout = '2s';

DELETE FROM config.feature_toggles
 WHERE key = 'client_serves_prompt_shaping'
    OR (NOT enabled AND (key = 'mod_lesson_delivery' OR starts_with(key, 'client_serves_')));
