-- #752: a captured request is inserted into requests.requests once, when it completes, with every
-- column final. The operator turn it opens and the agent instance it starts are written in the same
-- transaction after it, because each of those rows references the request (start_request_id,
-- first_request_id). Their ids are taken from their sequences first, and the request's references
-- to them are checked at commit instead of at the INSERT.
SET LOCAL lock_timeout = '2s';

ALTER TABLE requests.requests
    ALTER CONSTRAINT requests_operator_turn_id_fkey DEFERRABLE INITIALLY DEFERRED,
    ALTER CONSTRAINT requests_agent_instance_id_fkey DEFERRABLE INITIALLY DEFERRED;
