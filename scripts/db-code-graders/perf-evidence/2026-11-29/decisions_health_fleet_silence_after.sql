SELECT EXISTS (SELECT 1 FROM launch.fleets l
                WHERE l.state IN ('starting', 'running', 'stopping')
                   OR l.started_at >= now() - make_interval(hours => 24)
                   OR l.finished_at >= now() - make_interval(hours => 24));
-- EXPLAIN (ANALYZE, BUFFERS) on the live capture DB, 2026-11-29: Seq Scan on launch.fleets (123 rows),
-- Buffers shared hit=48, Execution Time 0.328 ms. Runs once per daily decisions_health pass.
