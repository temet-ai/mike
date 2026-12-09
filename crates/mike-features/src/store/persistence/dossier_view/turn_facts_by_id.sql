SELECT f.operator_turn_id, f.session_id, f.builder_version, f.built_at, f.max_request_id,
       f.prompt_kind, f.prompt_rule, f.prompt_kind_at_close, f.prompt_rule_at_close,
       f.next_state, f.next_genuine_request_id, f.next_genuine_turn_id, f.next_genuine_at,
       f.next_state_at_close, f.next_genuine_request_id_at_close,
       f.skipped_before_next, f.reply_window_segment_ids, f.reclassified_at,
       f.text_chars, f.text_cut_at, f.last_text_origin, f.text_spans,
       f.stop_request_id, f.stop_reason, f.aborted, f.interrupted, f.close_cause,
       f.checks_run, f.checks_count, f.checks_failed,
       f.ended_on, f.ended_on_version,
       coalesce(case when ks.kind_rule is distinct from 'none' then sessions.session_class_of(ks.kind) end, f.session_class) AS "session_class!",
       coalesce(case when ks.kind_rule is distinct from 'none' and ks.kind is not null then ks.kind_rule end, f.session_class_rule) AS "session_class_rule!"
  FROM memory.turn_facts f
  JOIN sessions.sessions ks ON ks.id = f.session_id
 WHERE f.operator_turn_id = $1
