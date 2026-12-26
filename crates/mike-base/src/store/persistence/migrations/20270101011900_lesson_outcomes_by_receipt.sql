-- #718: what came of a lesson is read from its receipt and not from a verdict in the same session.
--
-- sent_lesson_verdict marked a whole call right as soon as one of its lessons, found by session and two
-- minutes, had the verdict used. held_lesson_verdict marked a hold wrong when the lesson was used any time
-- later in the session. Both could take the supply of another decision, and both mixed up whether a lesson
-- applied, whether it was followed and whether the operator corrected the work.
--
-- decisions.evidence now holds one observation for each lesson and each of the first two questions, from
-- decisions.lesson_receipts, and only where the supply names the decision that sent it. No tool call shows
-- a correction. The old rows stay as history. No rate and no fit reads them.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.retired_labels (point, label_source, reason) VALUES
    ('lesson_supply', 'sent_lesson_verdict',
     'matched by session and two minutes, one label for a call about several lessons; decisions.evidence has each lesson''s receipt'),
    ('lesson_supply', 'held_lesson_verdict',
     'a later supply in the same session need not come from this hold; decisions.lesson_draws has the holds that were drawn')
ON CONFLICT (point, label_source) DO UPDATE SET reason = EXCLUDED.reason;
