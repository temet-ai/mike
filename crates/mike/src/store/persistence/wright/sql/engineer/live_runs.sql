SELECT i.id, i.session_uuid, i.state, i.host, i.machine_uuid, i.pid, i.deadline_at,
       COALESCE(b.stale, false) AS machine_down,
       COALESCE(b.heartbeat_at IS NOT NULL
                AND b.started_at > COALESCE(i.started_at, i.created_at), false) AS machine_restarted
  FROM wright.investigations i
  LEFT JOIN state.machine_beat b ON b.machine_uuid = i.machine_uuid
 WHERE i.state IN ('starting', 'running')
