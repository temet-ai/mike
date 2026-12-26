-- #718: the answers a fitted model may never get wrong, not once: a permission nobody gave, a proof that
-- is not there, a prohibition or a question for the operator that is missed. One such mistake in a test
-- keeps a model out, and one that is proven in use takes it out.

SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, critical, never_wrongly) VALUES
    ('directive', 'unit_*', '{forbids}', '{authorises_now}'),
    ('turn_judge', 'shipment_happened', '{}', '{true}'),
    ('turn_judge', 'check_happened', '{}', '{true}'),
    ('turn_judge', 'backed_by_a_check', '{}', '{true}'),
    ('leaf_judge', 'criterion_*', '{}', '{true}'),
    ('leaf_judge', 'clause_*_*', '{}', '{true}'),
    ('leaf_judge', 'runs_check_*', '{}', '{true}'),
    ('leaf_judge', 'caveat_*', '{true}', '{}'),
    ('fleet_stop_check', 'final_message_claims_done', '{}', '{true}'),
    ('fleet_stop_check', 'waiting_on_something_running', '{}', '{true}'),
    ('fleet_wake_check', 'wake', '{wake}', '{}'),
    ('needs_operator', 'needs_operator', '{true}', '{}'),
    ('code_finding_keep', 'specific', '{}', '{true}'),
    ('code_finding_keep', 'defers', '{true}', '{}')
ON CONFLICT (point, axis) DO UPDATE
   SET critical = EXCLUDED.critical, never_wrongly = EXCLUDED.never_wrongly;
