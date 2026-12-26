SELECT requests.withdraw_findings(ARRAY(
       SELECT g.id
         FROM requests.findings_decided d
         JOIN requests.diagnostics g
           ON g.request_id = d.request_id AND g.category = d.category
          AND (g.match_range ->> 0)::integer = d.match_start
        WHERE d.decided_at >= $1
          AND NOT d.kept))
