SELECT min(deliver_after) AS next_due FROM steering.interventions WHERE wake_state = 'pending';
