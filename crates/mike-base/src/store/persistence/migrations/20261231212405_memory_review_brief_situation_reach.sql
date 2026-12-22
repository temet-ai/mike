-- #705: the default memory review brief now also reads state.lesson_situation_reach. A stored copy of
-- the old default hides the new one; an edited brief is left alone.
DELETE FROM config.settings
 WHERE key = 'memory_review.brief'
   AND md5(value #>> '{}') = '99ce3b189d78b849cc450024a943be36';
