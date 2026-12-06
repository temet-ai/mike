INSERT INTO prompt_cache.scan_state (id, last_response_id) VALUES (1, 1)
ON CONFLICT (id) DO UPDATE SET last_response_id = EXCLUDED.last_response_id, updated_at = now()
 WHERE prompt_cache.scan_state.last_response_id < EXCLUDED.last_response_id;
