-- #718: three points compare the answers of one call with each other. A fitted model answers such a call
-- whole or not at all, and the comparison reads it with the caller's own rule, so they have no cut-offs:
--   topic_merge     the likeliest topic of the call is taken
--   proposal_order  the proposals are ranked by their chance
--   thread_status   the higher of finished and parked decides. Parked is asked only where the thread says
--                   that it is parked, and then with finished. No fitted model answers such a call, because
--                   parked could not be learnt (0.53 over unseen threads, 0.5 is chance). Finished alone can.
-- project_merge asks about one pair a call. Its suggestions start at 0.7. They are listed by chance, so
-- the whole list is read by one answerer (project_merge_suggest.rs), as the list of proposals is.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, whole_call) VALUES
    ('topic_merge', 'candidate_*', true),
    ('proposal_order', '*', true),
    ('thread_status', 'finished', true),
    ('thread_status', 'parked', true)
ON CONFLICT (point, axis) DO UPDATE SET whole_call = true, cutoffs = NULL;

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('project_merge', 'same', '{"true": 0.7, "false": 0.3}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;
