UPDATE wright.checks
   SET query = replace(query,
                       'JOIN requests.errors e ON e.request_id = r.id',
                       'JOIN requests.errors e ON e.request_id = r.id AND e.message <> ''client cancelled''')
 WHERE name = 'request_failures'
   AND strpos(query, '''client cancelled''') = 0;
