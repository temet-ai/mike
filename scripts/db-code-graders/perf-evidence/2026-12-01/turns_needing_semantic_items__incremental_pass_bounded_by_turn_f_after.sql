SELECT t.id AS turn_id, t.session_id, t.project_id AS project_id, t.start_request_id AS request_id,
        COALESCE(t.user_prompt, '') AS user_prompt,
        COALESCE(t.final_assistant_text, '') AS final_text,
        f.text_spans, t.created_at, t.closed_at
   FROM memory.operator_turns t
   JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  WHERE t.closed_at IS NOT NULL
    AND f.prompt_kind = 'genuine'
    AND f.session_class = 'operator' AND f.built_at >= '2026-11-30T07:07:00Z'::timestamptz AND t.id > 0 AND NOT EXISTS (
        SELECT 1 FROM memory.semantic_items i
         WHERE i.operator_turn_id = t.id AND i.kind IN ('turn_prompt', 'turn_ending')
           AND i.embedder_key = (SELECT e.embedder_key FROM memory.semantic_embedders e WHERE e.status = 'current' ORDER BY e.id DESC LIMIT 1) AND i.builder_version = 'semantic-items-v1') ORDER BY t.id LIMIT 64
