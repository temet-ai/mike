-- #645: the instruction files a location loads (CLAUDE.md, AGENTS.md, .claude/rules,
-- .claude/agents, .claude/skills), as the checkout watcher last read them. A gone location
-- keeps its last record.
SET LOCAL lock_timeout = '5s';

CREATE TABLE projects.location_instruction_files (
    location_uuid uuid NOT NULL REFERENCES projects.locations (location_uuid) ON DELETE CASCADE,
    rel_path text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('claude_md', 'agents_md', 'rule', 'agent', 'skill')),
    sha256 text NOT NULL,
    bytes bigint NOT NULL CHECK (bytes >= 0),
    seen_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (location_uuid, rel_path)
);
