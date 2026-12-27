WITH typed AS MATERIALIZED (
    SELECT t.id, t.session_id, t.project_id, t.created_at, t.start_request_id,
           f.text_chars = 0 AS is_unanswered,
           btrim(regexp_replace(regexp_replace(regexp_replace(t.user_prompt,
               '^\s*The user sent a new message while you were working:\s*', ''),
               '\s*This is how Claude Code surfaces messages the user sends.*$', ''),
               '\[Request interrupted by user[^\]]*\]', '', 'g'), E' \t\r\n') AS words
      FROM memory.operator_turns t
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      JOIN sessions.sessions s ON s.id = t.session_id
     WHERE t.created_at >= $1
       AND t.opened_by = 'operator'
       AND s.kind = 'interactive'
       AND NOT sessions.is_driven_by_a_program(s.launcher, s.cwd)
       AND f.prompt_kind = 'genuine'
       AND length(t.user_prompt) <= 2000
       AND t.user_prompt NOT LIKE '%[Image%'
       AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                        WHERE x.session_id = t.session_id AND x.withdrawn_at IS NULL
                          AND (x.operator_turn_id IS NULL OR x.operator_turn_id = t.id))
), asks AS MATERIALIZED (
    SELECT typed.*, row_number() OVER (PARTITION BY session_id ORDER BY created_at, id) AS nth
      FROM typed
     WHERE length(words) BETWEEN 20 AND 1500 AND left(words, 1) NOT IN ('<', '/')
), pairs AS MATERIALIZED (
    SELECT a.session_id, a.id AS turn_a, b.id AS turn_b, a.words AS text_a, b.words AS text_b,
           a.created_at AS at_a, b.created_at AS at_b, b.nth - a.nth AS apart,
           a.project_id AS project_a, b.project_id AS project_b,
           a.is_unanswered, a.start_request_id AS request_a, b.start_request_id AS request_b,
           similarity(a.words, b.words) AS alike,
           b.words ~* $2 AS adds
      FROM asks a
      JOIN asks b ON b.session_id = a.session_id AND b.nth BETWEEN a.nth + 1 AND a.nth + 3
                 AND b.created_at < a.created_at + interval '6 hours'
), replaced AS MATERIALIZED (
    -- The first message never got an answer, and the second one follows what the first one had followed. So
    -- it was sent in its place. How alike the two are plays no part.
    SELECT p.turn_a, p.turn_b
      FROM pairs p
      JOIN requests.requests ra ON ra.id = p.request_a
      JOIN requests.requests rb ON rb.id = p.request_b
     WHERE p.is_unanswered AND p.apart = 1 AND NOT p.adds
       AND p.text_a <> p.text_b
       AND ra.predecessor_request_id = rb.predecessor_request_id
), settled AS (
    SELECT p.*, r.turn_a IS NOT NULL AS replaces,
           count(*) FILTER (WHERE p.alike >= 0.6) OVER (PARTITION BY p.session_id) AS resent_in_session
      FROM pairs p
      LEFT JOIN replaced r ON r.turn_a = p.turn_a AND r.turn_b = p.turn_b
), kept AS MATERIALIZED (
    SELECT * FROM settled p
     WHERE p.replaces
        OR (p.resent_in_session <= 4
            AND ((p.adds AND p.apart = 1)
                 OR (p.alike >= 0.6 AND p.text_a <> p.text_b AND NOT p.adds)))
), prompt_vectors AS MATERIALIZED (
    -- A turn can hold several copies of its first prompt chunk. Equal copies count as one, and a turn
    -- whose copies differ in text, model or vector has no vector here.
    SELECT c.turn_id, min(c.embedding_model) AS embedding_model,
           any_value(c.chunk_embedding) AS embedding
      FROM (SELECT turn_a AS turn_id FROM kept UNION SELECT turn_b FROM kept) named
      JOIN memory.operator_turn_chunks c ON c.turn_id = named.turn_id AND c.chunk_idx = 0
      JOIN memory.chunk_roles r ON r.id = c.chunk_role_id AND r.code = 'prompt'
     GROUP BY c.turn_id
    HAVING count(DISTINCT c.chunk_text) = 1
       AND count(DISTINCT c.embedding_model) = 1
       AND count(DISTINCT c.chunk_embedding) = 1
)
SELECT p.session_id, decisions.learning_group(p.session_id) AS family,
       p.turn_a, p.turn_b, p.text_a, p.text_b, p.at_a, p.at_b, p.adds, p.replaces, p.alike::float8 AS alike,
       (va.embedding <=> vb.embedding)::float8 AS distance,
       jsonb_build_array(decisions.learning_origin('turn', p.turn_a::text),
                         decisions.learning_origin('turn', p.turn_b::text)) AS origins
  FROM kept p
  JOIN prompt_vectors va ON va.turn_id = p.turn_a
  JOIN prompt_vectors vb ON vb.turn_id = p.turn_b AND vb.embedding_model = va.embedding_model
 ORDER BY p.turn_b, p.turn_a
