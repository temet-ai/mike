UPDATE wright.investigations SET cost_usd = $2 WHERE id = $1 AND state <> 'reconciled'
