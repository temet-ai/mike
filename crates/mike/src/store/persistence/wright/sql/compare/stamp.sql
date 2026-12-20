UPDATE wright.findings SET compared_at = now() WHERE id = $1 AND compared_at IS NULL
