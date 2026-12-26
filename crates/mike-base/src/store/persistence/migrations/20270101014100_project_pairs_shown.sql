-- #718: whether a person had seen mike's answer about two projects.
--
-- The projects page lists pairs that mike takes for one repository. Which ones it had listed was only in the
-- memory of one process. After a restart, or on another machine, a listed pair passed for one that nobody
-- had asked about. A blind check could be drawn on it as well, and those answers do train and test a model.
--
-- A pair is now stored in projects.pair_offers before it goes out. Builds without this migration keep no
-- offers, on this machine or another one, so a suggestion in their records counts as one that may have been
-- seen. That holds for all earlier suggestions too, and needs no order between the machines: a pair is never
-- taken for unseen because a machine is still on an old build.
--
-- Whoever can reach mike's API can merge two projects or call them different. Neither is the operator's
-- proven word, so both sources are kept for review and no fit reads them.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS projects.pair_offers (
    id         bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    pair_key   text        NOT NULL CHECK (pair_key ~ '^pair:[0-9a-f-]{36}/[0-9a-f-]{36}$'),
    version    text        NOT NULL CHECK (btrim(version) <> ''),
    attempt_id uuid,
    offered_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT pair_offers_once UNIQUE NULLS NOT DISTINCT (pair_key, version, attempt_id)
);

COMMENT ON TABLE projects.pair_offers IS
    'Pairs of projects that mike suggested as one repository, written before the list goes out. One row per pair, version and attempt; offered_at is the first time. It shows that mike sent the pair, not that somebody read it.';
COMMENT ON COLUMN projects.pair_offers.pair_key IS
    'pair:<smaller project uuid>/<larger one>, as decisions.items.item_key has it at project_merge.';
COMMENT ON COLUMN projects.pair_offers.version IS
    'The question set and who answered: a model with its revision, or the rules with their version and the rule. A person who saw the pair in any version has seen it.';
COMMENT ON COLUMN projects.pair_offers.attempt_id IS
    'The decisions.attempts row whose answer was sent. It has no foreign key, because attempts are written in the background and an offer is not. NULL: the attempt was not recorded.';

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
            WHERE a.record_id = r.id);

COMMENT ON VIEW projects.pairs_shown IS
    'Pairs whose suggestion a person has seen or may have seen. is_known: a row of projects.pair_offers. Otherwise the suggestion is from a build that kept no offers, so nobody knows whether it was listed. Such a build is recognised by its effects, which do not name their attempt as the destination.';

ALTER TABLE projects.pair_decisions
    ADD COLUMN IF NOT EXISTS mikes_answer text NOT NULL DEFAULT 'unknown'
        CONSTRAINT pair_decisions_mikes_answer_check CHECK (mikes_answer IN ('shown', 'unknown', 'not_shown')),
    ADD COLUMN IF NOT EXISTS came_through text
        CONSTRAINT pair_decisions_came_through_check CHECK (came_through IN ('web_app', 'api')),
    DROP COLUMN IF EXISTS suggested;

COMMENT ON COLUMN projects.pair_decisions.mikes_answer IS
    'Whether mike''s answer about the pair had been given to a person before the decision: in the list of suggestions or on the Decisions page. unknown: a build that kept no offers had suggested it, or it could not be read.';
COMMENT ON COLUMN projects.pair_decisions.came_through IS
    'web_app: the call came from mike''s own page. api: from anything else. Neither proves who decided. NULL: not recorded.';

CREATE OR REPLACE FUNCTION decisions.answer_was_shown(of_item bigint, until timestamptz)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.items own
          JOIN decisions.opportunities asked ON asked.id = own.opportunity_id
          JOIN decisions.items i ON i.item_key = own.item_key AND i.axis = own.axis
          JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = asked.point
          JOIN decisions.answers_shown a ON a.item_id = i.id
         WHERE own.id = of_item
           AND a.shown_at <= until)
        OR EXISTS (
        SELECT 1
          FROM decisions.items own
          JOIN decisions.opportunities asked ON asked.id = own.opportunity_id
                                            AND asked.point = 'project_merge'
          JOIN projects.pairs_shown p ON p.pair_key = own.item_key
         WHERE own.id = of_item
           AND p.shown_at <= until)
$$;

COMMENT ON FUNCTION decisions.answer_was_shown(bigint, timestamptz) IS
    'Whether mike''s answer about this thing had been shown by then, in this decision or in another one that asked the same: on the Decisions page, or for two projects in the list of suggestions (projects.pairs_shown).';

UPDATE decisions.learning_sources
   SET role = 'review',
       observes = 'Two projects were made one, or called different, on mike''s own page, and mike''s answer about them had not been shown.',
       reason = 'Whoever reaches the page can decide, and nothing shows who did. It says what became of the pair, and cannot teach a fit.'
 WHERE (point, axis, source) = ('project_merge', 'same', 'project_decision');

UPDATE decisions.learning_sources
   SET observes = 'The same decision about a pair where mike''s answer had been shown, or may have been.'
 WHERE (point, axis, source) = ('project_merge', 'same', 'decision_on_suggestion');
