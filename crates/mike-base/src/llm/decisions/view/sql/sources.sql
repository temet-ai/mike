SELECT s.axis, s.source, s.version, s.writer, s.role, s.observes, s.reason
  FROM decisions.learning_sources s
 WHERE s.point = $1
 ORDER BY s.axis, s.source
