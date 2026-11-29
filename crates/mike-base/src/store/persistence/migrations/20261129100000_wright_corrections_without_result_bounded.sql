-- 20261129060000 seeded corrections_without_result without a row bound. Every seeded Wright query
-- ends in LIMIT 200 (catalogue_tests), so this one does too. Its result has at most four rows.
UPDATE wright.checks
   SET query = query || E'\n LIMIT 200',
       updated_at = now()
 WHERE name = 'corrections_without_result'
   AND query NOT LIKE '%LIMIT 200%';
