WITH message AS (
    SELECT m.session_id, m.message_id, m.said
      FROM unnest($1::bigint[], $2::bigint[], $3::text[]) AS m(session_id, message_id, said)
), line AS (
    SELECT DISTINCT m.message_id, btrim(x.line, E' \t\r>*-') AS line
      FROM message m
     CROSS JOIN LATERAL regexp_split_to_table(m.said, E'\n') AS x(line)
     WHERE char_length(btrim(x.line, E' \t\r>*-')) >= $4
), earlier AS (
    SELECT m.message_id, o.id, o.place, o.words
      FROM message m
     CROSS JOIN LATERAL (
           SELECT t.id, t.final_assistant_text AS words,
                  row_number() OVER (
                      ORDER BY (t.opened_by IS NULL OR t.opened_by IN ('operator', 'launcher')) DESC,
                               t.start_request_id DESC) AS place
             FROM memory.operator_turns t
            WHERE t.session_id = m.session_id
              AND t.start_request_id < m.message_id
            ORDER BY place
            LIMIT 20) o
), quoted AS (
    SELECT e.message_id, count(*) AS turns, bool_or(e.place = 1) AS is_newest,
           array_agg(e.id ORDER BY e.place) AS ids
      FROM earlier e
     WHERE EXISTS (SELECT 1 FROM line l
                    WHERE l.message_id = e.message_id AND strpos(e.words, l.line) > 0)
     GROUP BY e.message_id
), placed AS (
    SELECT e.message_id,
           max(e.id) FILTER (WHERE e.place = 1) AS later_id,
           max(e.id) FILTER (WHERE e.place = 2) AS earlier_id
      FROM earlier e
     GROUP BY e.message_id
), waited AS (
    SELECT m.message_id, extract(epoch FROM coalesce(r.created_at, now()) - p.completed_at)::real AS seconds
      FROM message m
      LEFT JOIN requests.requests r ON r.id = m.message_id
     CROSS JOIN LATERAL (
           SELECT q.completed_at
             FROM requests.requests q
             JOIN requests.turn_origins o ON o.id = q.turn_origin_id
                                         AND o.code IN ('primary', 'primary_first')
            WHERE q.session_id = m.session_id
              AND q.id < m.message_id
              AND q.claude_code_agent_id IS NULL
            ORDER BY q.id DESC
            LIMIT 1) p
), weighed AS (
    SELECT p.message_id, p.later_id, p.earlier_id, q.ids, w.seconds,
           q.message_id IS NOT NULL AS is_quoted,
           q.message_id IS NOT NULL AND NOT q.is_newest AND q.turns = 1 AS quotes_one,
           q.message_id IS NOT NULL AND NOT q.is_newest AND q.turns > 1 AS quotes_several
      FROM placed p
      LEFT JOIN quoted q ON q.message_id = p.message_id
      LEFT JOIN waited w ON w.message_id = p.message_id
)
SELECT m.message_id, m.session_id,
       CASE WHEN w.quotes_several THEN w.ids[1] ELSE w.later_id END AS later_turn_id,
       CASE WHEN w.quotes_several THEN w.ids[2]
            WHEN w.quotes_one THEN w.ids[1]
            ELSE w.earlier_id END AS earlier_turn_id,
       CASE WHEN w.quotes_one THEN 'the_earlier_exchange'
            WHEN NOT w.quotes_several THEN 'the_later_exchange' END AS read_as,
       w.is_quoted,
       CASE WHEN w.quotes_several THEN 'several_quotes'
            WHEN NOT w.is_quoted AND w.seconds < $5 THEN 'typed_ahead' END AS open_because,
       w.seconds AS seconds_after
  FROM weighed w
  JOIN message m ON m.message_id = w.message_id
