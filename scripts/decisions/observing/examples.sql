SELECT jsonb_build_object('point', e.point, 'axis', e.axis, 'examples', count(*),
                          'from_sessions', count(*) FILTER (WHERE e.source = 'session_observation_v1'))
  FROM decisions.learning_evidence e
 GROUP BY e.point, e.axis;
