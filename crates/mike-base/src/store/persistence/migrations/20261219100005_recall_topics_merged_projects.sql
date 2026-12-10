-- Project state, stage B (#663): recall topics kept under a merged-away project move to the
-- live target, with the merge's rule (crates/mike/src/store/persistence/project_merge.rs): a
-- known mapping beats a negative answer, and between two of a kind the newer wins.
SET LOCAL lock_timeout = '5s';

INSERT INTO memory.recall_topics (project_id, topic, mapped, seen_at)
SELECT DISTINCT ON (p.merged_into_id, t.topic) p.merged_into_id, t.topic, t.mapped, t.seen_at
  FROM memory.recall_topics t
  JOIN projects.projects p ON p.id = t.project_id
 WHERE p.merged_into_id IS NOT NULL
 ORDER BY p.merged_into_id, t.topic, (t.mapped IS NOT NULL) DESC, t.seen_at DESC
ON CONFLICT (project_id, topic) DO UPDATE
   SET mapped = EXCLUDED.mapped, seen_at = EXCLUDED.seen_at
 WHERE (EXCLUDED.mapped IS NOT NULL AND memory.recall_topics.mapped IS NULL)
    OR ((EXCLUDED.mapped IS NULL) = (memory.recall_topics.mapped IS NULL)
        AND EXCLUDED.seen_at > memory.recall_topics.seen_at);

DELETE FROM memory.recall_topics t
 USING projects.projects p
 WHERE p.id = t.project_id AND p.merged_into_id IS NOT NULL;
