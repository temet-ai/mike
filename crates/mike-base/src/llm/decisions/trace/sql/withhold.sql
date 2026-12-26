SELECT decisions.withdraw_texts_of(ARRAY(
       SELECT decisions.made_from_left_out(ARRAY(
              SELECT (e.opportunity ->> 'id')::uuid
                FROM jsonb_to_recordset($1) AS e(opportunity jsonb)))), '{}')
