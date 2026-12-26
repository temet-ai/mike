SELECT m.point, m.part, m.from_answerer, m.to_answerer, m.labels, m.from_right, m.to_right,
       m.difference_low, m.difference_high, m.source, m.moved_at
  FROM decisions.moves m
 WHERE m.point = $1
 ORDER BY m.moved_at DESC, m.id DESC
