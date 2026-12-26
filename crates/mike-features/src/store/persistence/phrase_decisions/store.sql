INSERT INTO requests.diagnostic_decisions
       (request_id, category, match_start, match_end, analyzer, matched_text, advice,
        kept, decided_by, written_as, other_hits, found_at, record_id)
SELECT $1, d.category, d.match_start, d.match_end, d.analyzer, d.matched_text, d.advice,
       d.kept, d.decided_by, d.written_as, d.other_hits, d.found_at, $2
  FROM jsonb_to_recordset($3::jsonb) AS d(
       category text, analyzer text, matched_text text, match_start integer, match_end integer,
       advice text, kept boolean, decided_by text, written_as text, other_hits jsonb,
       found_at timestamptz)
ON CONFLICT (request_id, category, match_start) DO NOTHING
