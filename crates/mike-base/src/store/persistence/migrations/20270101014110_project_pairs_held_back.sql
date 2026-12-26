-- #718: a fair sample of project pairs for blind checks.
--
-- mike asks about a pair because the projects page is open, and that page lists every pair it takes for one
-- repository. So those could not be judged blind any more, and a blind check could only get the pairs that
-- mike had called different. A model judged on them is not judged on what the point is asked.
--
-- Every pair now enters projects.pair_samples before mike is asked about it. One in five, at random and
-- before there is an answer, is kept off the list for 14 days, whatever the answer is. At project_merge only
-- those pairs count as a random draw (blind_check, whole_point). A check on any other pair is a hard case
-- (blind_check_hard), which puts no model in force. A pair that an earlier build had asked about does not
-- take part, because it may have been listed.
--
-- The projects page says how many pairs are kept back, without mike's answer. Whoever asks to see them gets
-- them, and that ends the hold for all of them: a pair that is missing from the full list gives the answer
-- away as well. Merging two projects by hand is never held up.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS projects.pair_samples (
    pair_key    text             PRIMARY KEY CHECK (pair_key ~ '^pair:[0-9a-f-]{36}/[0-9a-f-]{36}$'),
    entered_at  timestamptz      NOT NULL DEFAULT now(),
    chance      double precision CHECK (chance > 0 AND chance < 1),
    is_held     boolean          NOT NULL,
    held_until  timestamptz,
    released_at timestamptz,
    CONSTRAINT pair_samples_held_from_a_draw CHECK (NOT is_held OR chance IS NOT NULL),
    CONSTRAINT pair_samples_held_has_an_end CHECK (is_held = (held_until IS NOT NULL)),
    CONSTRAINT pair_samples_release_of_a_hold CHECK (is_held OR released_at IS NULL)
);

COMMENT ON TABLE projects.pair_samples IS
    'Every pair of projects that mike compares, entered before it is asked about, and whether the draw kept it off the list of suggestions. A row is the proof that a blind check on the pair is part of a fair sample.';
COMMENT ON COLUMN projects.pair_samples.chance IS
    'The chance to be held back, the same for every pair and drawn before there is an answer. NULL: an earlier build had asked about the pair, so it did not take part.';
COMMENT ON COLUMN projects.pair_samples.held_until IS
    'When the hold ends by itself. It lasts longer only while a blind check on the pair is open, and ends with the answer.';
COMMENT ON COLUMN projects.pair_samples.released_at IS
    'When somebody asked to see the pairs that are held back. From then on mike''s answer counts as shown, for a pair that was listed and for one that was not.';

CREATE OR REPLACE FUNCTION projects.pair_is_held(of_pair text)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM projects.pair_samples s
          LEFT JOIN LATERAL (
                SELECT bool_or(b.answered_at IS NOT NULL) AS is_answered,
                       bool_or(b.answered_at IS NULL AND b.drawn_at > now() - interval '7 days') AS is_open
                  FROM decisions.items i
                  JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = 'project_merge'
                  JOIN decisions.blind_checks b ON b.item_id = i.id
                 WHERE i.item_key = s.pair_key) c ON true
         WHERE s.pair_key = of_pair
           AND s.is_held
           AND s.released_at IS NULL
           AND c.is_answered IS NOT TRUE
           AND (s.held_until > now() OR c.is_open IS TRUE))
$$;

COMMENT ON FUNCTION projects.pair_is_held(text) IS
    'Whether a pair is kept off the list of suggestions now, for a blind check. An open check counts for the 7 days in which it can be answered.';

CREATE OR REPLACE FUNCTION projects.random_draw_needs_a_held_pair()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1
                 FROM decisions.items i
                 JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = 'project_merge'
                WHERE i.id = NEW.item_id AND NOT projects.pair_is_held(i.item_key)) THEN
        RAISE EXCEPTION 'blind check on item %: this pair of projects was not held back, so it is no random draw',
            NEW.item_id USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;

DROP TRIGGER IF EXISTS trg_blind_check_random_pair ON decisions.blind_checks;
CREATE TRIGGER trg_blind_check_random_pair BEFORE INSERT ON decisions.blind_checks
    FOR EACH ROW WHEN (NEW.is_uniform) EXECUTE FUNCTION projects.random_draw_needs_a_held_pair();

CREATE OR REPLACE VIEW projects.pairs_shown AS
SELECT o.pair_key, o.offered_at AS shown_at, true AS is_known
  FROM projects.pair_offers o
UNION ALL
SELECT 'pair:' || least(s.project_uuid, t.project_uuid) || '/' || greatest(s.project_uuid, t.project_uuid),
       r.created_at, false
  FROM decisions.records r
  JOIN projects.projects s ON s.id = (r.composed -> 'verdict' ->> 'source_project_id')::bigint
  JOIN projects.projects t ON t.id = (r.composed -> 'verdict' ->> 'target_project_id')::bigint
 WHERE r.point = 'project_merge'
   AND r.applied = 'suggested'
   AND NOT EXISTS (
           SELECT 1
             FROM decisions.attempts a
             JOIN decisions.effects e ON e.attempt_id = a.id AND e.consumer = 'project_list'
                                     AND e.destination = a.id::text
            WHERE a.record_id = r.id)
UNION ALL
SELECT h.pair_key, h.released_at, false
  FROM projects.pair_samples h
 WHERE h.released_at IS NOT NULL;

COMMENT ON VIEW projects.pairs_shown IS
    'Pairs whose suggestion a person has seen or may have seen. is_known: a row of projects.pair_offers. Otherwise the suggestion is from a build that kept no offers, so nobody knows whether it was listed (such a build is recognised by its effects, which do not name their attempt as the destination), or the pair was held back until somebody asked to see those.';

UPDATE decisions.learning_sources
   SET observes = 'The operator''s typed answer about a pair that a draw had kept off the list before mike was asked.',
       reason = 'Every new pair had the same chance to be held back, whatever mike answered, and nobody had seen the answer.',
       whole_point = true
 WHERE (point, source) = ('project_merge', 'blind_check');

UPDATE decisions.learning_sources
   SET observes = 'The operator''s typed answer about a pair that no draw had kept off the list.',
       reason = 'The pairs that mike takes for one repository are listed at once, so mostly pairs it calls different are left. They train and put no model in force.',
       whole_point = false
 WHERE (point, source) = ('project_merge', 'blind_check_hard');
