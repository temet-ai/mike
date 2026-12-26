-- The names of the tools that sessions have called, read by steps through the index on the name.
WITH RECURSIVE names AS (
    (SELECT tool_name FROM tools.uses ORDER BY tool_name LIMIT 1)
    UNION ALL
    SELECT later.tool_name
      FROM names n
     CROSS JOIN LATERAL (
           SELECT u.tool_name FROM tools.uses u
            WHERE u.tool_name > n.tool_name
            ORDER BY u.tool_name
            LIMIT 1) later
)
SELECT tool_name FROM names
