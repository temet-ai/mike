-- #697: audience 'stage_role' is for one role of a program's sessions. audience_role names it as
-- <launcher>:<role, else stage>, for example temet_work:reviewer.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lessons ADD COLUMN IF NOT EXISTS audience_role text;
ALTER TABLE memory.lessons DROP CONSTRAINT IF EXISTS lessons_audience_check;
ALTER TABLE memory.lessons ADD CONSTRAINT lessons_audience_check
    CHECK (audience IN ('operator', 'any', 'stage_role')) NOT VALID;
ALTER TABLE memory.lessons ADD CONSTRAINT lessons_audience_role_check
    CHECK ((audience IS NOT DISTINCT FROM 'stage_role') = (audience_role IS NOT NULL)) NOT VALID;
