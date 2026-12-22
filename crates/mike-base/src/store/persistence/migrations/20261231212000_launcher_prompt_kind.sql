-- #696: a prompt a program wrote gets a kind of its own, 'launcher-prompt'.
INSERT INTO prompt_kinds.kinds (code) VALUES ('launcher-prompt') ON CONFLICT DO NOTHING;
